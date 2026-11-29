// Observe the source PlaceLabels prefix without editing the pinned Go checkout.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const root = resolve(checkout);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 24_000_000, cwd: root };
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin && execFileSync('git', ['rev-parse', 'HEAD'], options).trim() === pin);
const scratch = await mkdtemp(join(tmpdir(), 'tala-place-labels-'));
try {
  const engine = 'd2layouts/d2talalayout/internal/engine';
  const labeling = 'd2layouts/d2talalayout/internal/labeling';
  const source = join(root, labeling, 'placement.go');
  let observed = await readFile(source, 'utf8');
  const location = 'const location = "PlaceLabels"';
  const prefix = 'var placedFakeNodes []*layoutgraph.Node';
  const afterPreflight = '\tsnapshot := captureLabelPlacement(g, nil)';
  const next = '// we want to find the best edge label position';
  const initial = observed.indexOf(prefix, observed.indexOf(location));
  const nextStage = observed.indexOf(next, initial);
  assert(initial >= 0 && nextStage > initial);
  observed =
    observed.slice(0, nextStage) +
    `
    if observer, ok := ctx.(interface{ LabelNodePrefix([]*layoutgraph.Node) bool }); ok && observer.LabelNodePrefix(placedFakeNodes) { return nil }
    ` +
    observed.slice(nextStage);
  observed =
    observed.slice(0, initial) +
    `
    if observer, ok := ctx.(interface{ LabelStageWork(int64) }); ok {
      defer func() { observer.LabelStageWork(guard.used) }()
    }
    ` +
    observed.slice(initial);
  assert.equal(observed.split(afterPreflight).length, 2);
  observed = observed.replace(
    afterPreflight,
    `
    if observer, ok := ctx.(interface{ LabelStagePreflight() }); ok { observer.LabelStagePreflight() }
    ` + afterPreflight
  );
  const edgePlacement = join(root, labeling, 'edge_placement.go');
  const originalEdges = await readFile(edgePlacement, 'utf8');
  const repairBoundary = '\tif len(collisions) == 0 {';
  assert.equal(originalEdges.split(repairBoundary).length, 2);
  const instrumentedEdges = join(scratch, 'edge_placement.go');
  await writeFile(
    instrumentedEdges,
    originalEdges.replace(
      repairBoundary,
      `
    if observer, ok := guard.ctx.(interface{ LabelStageGreedy(int64, int) }); ok {
      observer.LabelStageGreedy(guard.used, len(collisions))
    }
    ` + repairBoundary
    )
  );
  const instrumented = join(scratch, 'placement.go');
  const observer = join(scratch, 'placement_observer_test.go');
  const helper = join(scratch, 'helper.go');
  const routed = join(scratch, 'routed_seed_test.go');
  await writeFile(instrumented, observed);
  await copyFile(new URL('trace-source-place-labels-test.go.txt', import.meta.url), observer);
  await copyFile(new URL('trace-source-place-labels-observer.go.txt', import.meta.url), helper);
  await copyFile(new URL('trace-source-place-labels-engine-test.go.txt', import.meta.url), routed);
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [source]: instrumented,
        [edgePlacement]: instrumentedEdges,
        [join(root, labeling, 'ferrigura_place_labels_observer_test.go')]: observer,
        [join(root, labeling, 'ferrigura_place_labels_observer.go')]: helper,
        [join(root, engine, 'ferrigura_place_labels_routed_test.go')]: routed,
      },
    })
  );
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^Test(PilotSourcePlaceLabel(NodePrefix|FullStage|RoutedSeeds|Repaired)|FixedCaptionReservesSpaceInEitherDeclarationOrder|PlaceLabels(CancellationDuringOverlap|WorkLimitDuringOverlap|Panic)RestoresExactLabelState|ParallelLabelRepairKeepsCompletedPlacementWhenBudgetRunsOut)$',
      '-v',
      `./${labeling}`,
      `./${engine}`,
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const marker = 'TALA_SOURCE_PLACE_LABELS ';
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n')
  );
  const cases = lines
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(cases.length, 100);
  const results = JSON.parse(
    execFileSync(resolve(native), ['--source-place-labels'], {
      ...options,
      input: `[${cases.map(({ input }) => input).join(',')}]`,
    })
  );
  assert.equal(results.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(results[index], expected, name);
  }
  const complete = cases.find(({ name }) => name === 'repair-complete');
  const exhausted = cases.find(({ name }) => name === 'repair-exhausted');
  assert(complete?.collisions > 0 && exhausted?.collisions > 0);
  assert.equal(exhausted.expected.status, 'ok');
  assert.notDeepEqual(exhausted.expected.edges, complete.expected.edges);
  const cancelled = cases.find(({ name }) => name === 'cancel-after-first-mutated-icon');
  assert.equal(cancelled?.expected.status, 'cancelled');
  console.log(
    `First source post-mutation cancellation at poll ${JSON.parse(cancelled.input).cancelAt}.`
  );
  console.log(
    `Matched ${cases.length} pinned PlaceLabels prefix and full-stage geometry, work and cancellation checkpoints.`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
