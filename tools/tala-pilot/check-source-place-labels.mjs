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
  const labeling = 'd2layouts/d2talalayout/internal/labeling';
  const source = join(root, labeling, 'placement.go');
  let observed = await readFile(source, 'utf8');
  const location = 'const location = "PlaceLabels"';
  const prefix = 'var placedFakeNodes []*layoutgraph.Node';
  const next = '// we want to find the best edge label position';
  const initial = observed.indexOf(prefix, observed.indexOf(location));
  const nextStage = observed.indexOf(next, initial);
  assert(initial >= 0 && nextStage > initial);
  observed = observed.slice(0, nextStage) + `
    if observer, ok := ctx.(interface{ LabelNodePrefix([]*layoutgraph.Node) bool }); ok && observer.LabelNodePrefix(placedFakeNodes) { return nil }
    ` + observed.slice(nextStage);
  observed = observed.slice(0, initial) + `
    if observer, ok := ctx.(interface{ LabelStageWork(int64) }); ok {
      defer func() { observer.LabelStageWork(guard.used) }()
    }
    ` + observed.slice(initial);
  const instrumented = join(scratch, 'placement.go');
  const observer = join(scratch, 'placement_observer_test.go');
  await writeFile(instrumented, observed);
  await copyFile(new URL('trace-source-place-labels-test.go.txt', import.meta.url), observer);
  const overlay = join(scratch, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: {
    [source]: instrumented,
    [join(root, labeling, 'ferrigura_place_labels_observer_test.go')]: observer,
  } }));
  const go = spawnSync('go', ['test', '-mod=readonly', '-count=1', `-overlay=${overlay}`, '-run',
    '^Test(PilotSourcePlaceLabelNodePrefix|FixedCaptionReservesSpaceInEitherDeclarationOrder)$', '-v', `./${labeling}`],
  { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } });
  if (go.error) throw go.error;
  const marker = 'TALA_SOURCE_PLACE_LABELS ';
  const lines = go.stdout.split('\n');
  assert.equal(go.status, 0, go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n'));
  const cases = lines.filter((line) => line.startsWith(marker)).map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(cases.length, 41);
  const results = JSON.parse(execFileSync(resolve(native), ['--source-place-labels'], {
    ...options, input: `[${cases.map(({ input }) => input).join(',')}]`,
  }));
  assert.equal(results.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(results[index], expected, name);
  }
  console.log(`Matched ${cases.length} pinned PlaceLabels node/icon, obstacle, work and cancellation checkpoints.`);
} finally {
  await rm(scratch, { recursive: true, force: true });
}
