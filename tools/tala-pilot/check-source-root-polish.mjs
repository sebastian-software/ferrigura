// Compare whole-layout root polish using snapshots of actual pinned Go winners.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native test executable.');
const root = resolve(checkout);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 32_000_000, cwd: root };
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin && execFileSync('git', ['rev-parse', 'HEAD'], options).trim() === pin);

const scratch = await mkdtemp(join(tmpdir(), 'tala-root-polish-'));
try {
  const packagePath = 'd2layouts/d2talalayout';
  const sourcePath = join(root, packagePath, 'layout.go');
  let source = await readFile(sourcePath, 'utf8');
  for (const [name, call] of [
    ['near', 'tightenPinnedNear(graph, best)'],
    ['frame', 'clearPinnedFrameNeighbor(graph, best.graph)'],
    ['isolatedDecoration', 'clearIsolatedFrameDecoration(graph, best.graph)'],
    ['crowdedCaptions', 'clearCrowdedCaptions(graph, best.graph)'],
    ['stepConnectors', 'clearStepConnectorDecorations(graph, best.graph)'],
  ]) {
    assert.equal(source.split(call).length, 2);
    source = source.replace(
      call,
      `
      observe_${name} := beginRootPolishObservation(ctx, graph, best, "${name}")
      ${call}
      finishRootPolishObservation(observe_${name}, best.graph)
    `
    );
  }
  const patched = join(scratch, 'layout.go');
  await writeFile(patched, source);
  const replacements = { [sourcePath]: patched };
  for (const [path, file, fixture] of [
    [packagePath, 'tala_root_polish_observer.go', 'trace-source-root-polish.go.txt'],
    [packagePath, 'tala_root_polish_test.go', 'trace-source-root-polish-test.go.txt'],
    [
      packagePath + '/internal/labeling',
      'tala_root_polish_labels.go',
      'trace-source-place-labels-observer.go.txt',
    ],
  ]) {
    const dest = join(scratch, file);
    await copyFile(new URL(fixture, import.meta.url), dest);
    replacements[join(root, path, file)] = dest;
  }
  const overlay = join(scratch, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: replacements }));
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^Test(PilotSourceRootPolish|PinnedNearClosesOnlyTheRequestedGap|PinnedFrameClearsNeighborWithItsAuthoredHeight|AnchoredCaptionUsesSpaceInsideTheExistingFrame|IsolatedOvalClearsTitleWithoutGrowing|IsolatedFrameClearsCenteredIconOnlyWithRoom|FusedStepCaptionsUseEmptySpaceWithinFrame|FixedIconUsesAvailableSpaceForAutomaticCaption|StepConnectorClearsAnchoredDecoration|UncertainStepCaptionCenterline)$',
      '-v',
      `./${packagePath}`,
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const marker = 'TALA_SOURCE_ROOT_POLISH ';
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n')
  );
  const rows = lines
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(rows.length, 195); // The external near case is not a whole layout.
  if (process.env.TALA_ROOT_POLISH_RECEIPT) {
    await writeFile(process.env.TALA_ROOT_POLISH_RECEIPT, JSON.stringify(rows));
  }
  const cases = join(scratch, 'cases.json');
  await writeFile(cases, JSON.stringify(rows.map(({ input }) => input)));
  const rust = spawnSync(
    resolve(native),
    ['source_root_polish_matches_pinned_go', '--nocapture', '--ignored'],
    {
      ...options,
      env: { ...process.env, TALA_ROOT_POLISH_INPUT: cases },
    }
  );
  if (rust.error) throw rust.error;
  assert.equal(rust.status, 0, rust.stderr);
  const outputs = rust.stdout
    .split('\n')
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(outputs.length, rows.length);
  for (const [index, { name, expected }] of rows.entries())
    assert.deepEqual(outputs[index], expected, name);
  for (const name of ['near-named/near', 'frame-overlapping/frame']) {
    const changed = rows.find((row) => row.name === name);
    assert(
      changed.expected.nodes.some((row) => !row.positionPreserved),
      name
    );
  }
  const before = (row, node) => row.input.fixture.graph.nodes.find(({ id }) => id === node.id);
  const changedOrigin = (name) => {
    const row = rows.find((row) => row.name === name);
    assert(
      row.expected.nodes.some((node) => {
        const { topLeft } = before(row, node);
        return [topLeft.x, topLeft.y].some((value, axis) => {
          const bits = Buffer.alloc(8);
          bits.writeDoubleBE(value);
          return bits.toString('hex') !== node.body[axis];
        });
      }),
      name
    );
  };
  changedOrigin('anchored-circle/isolatedDecoration');
  changedOrigin('center-icon-320/isolatedDecoration');
  for (const name of ['fused-steps/crowdedCaptions', 'icon-caption-in-frame/crowdedCaptions']) {
    const row = rows.find((row) => row.name === name);
    assert(
      row.expected.nodes.some(
        (node, index) =>
          node.captionPosition !== (row.input.fixture.nodes[index].caption?.[0] ?? null)
      ),
      name
    );
  }
  for (const name of ['step-anchored-1/stepConnectors', 'step-center-2/stepConnectors']) {
    const row = rows.find((row) => row.name === name);
    assert.equal(row.expected.edges.filter((edge) => !edge.backingPreserved).length, 1, name);
  }
  console.log(`Matched ${outputs.length} stock Go root polish results.`);
} finally {
  await rm(scratch, { recursive: true, force: true });
}
