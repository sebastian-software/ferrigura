// Run the selected route controller against the pinned Go implementation.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const root = resolve(checkout);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 32_000_000, cwd: root };
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin && execFileSync('git', ['rev-parse', 'HEAD'], options).trim() === pin);
const scratch = await mkdtemp(join(tmpdir(), 'tala-refine-selected-'));
try {
  const layout = 'd2layouts/d2talalayout';
  const source = join(root, layout, 'selected_routes.go');
  let original = await readFile(source, 'utf8');
  for (const [name, call] of [
    ['HierarchyCorridors', 'if err := routing.RefineHierarchyCorridors'],
    ['HierarchyFanPorts', 'if err := routing.RefineHierarchyFanPorts'],
    ['OrdinaryLabelRoutes', 'if err := routing.RefineOrdinaryLabelRoutes'],
    ['OrdinaryDetours', 'if err := routing.RefineOrdinaryDetours'],
    ['OrdinaryFanLanes', 'if err := routing.RefineOrdinaryFanLanes'],
    ['LabeledLanes', 'routing.RefineLabeledLanes(g)'],
  ]) {
    assert.equal(original.split(call).length, 2);
    original = original.replace(call, `if observer, ok := ctx.(interface{ SelectedRefinement(string) }); ok {
      observer.SelectedRefinement("${name}")
    }
    ${call}`);
  }
  const observed = join(scratch, 'selected_routes.go');
  await writeFile(observed, original);
  const replacements = { [source]: observed };
  for (const [owner, filename, fixture] of [
    [layout, 'ferrigura_refine_selected_test.go', 'trace-source-refine-selected-test.go.txt'],
    [layout + '/internal/labeling', 'ferrigura_label_fixture.go', 'trace-source-place-labels-observer.go.txt'],
  ]) {
    const destination = join(scratch, filename);
    await copyFile(new URL(fixture, import.meta.url), destination);
    replacements[join(root, owner, filename)] = destination;
  }
  const overlay = join(scratch, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: replacements }));
  const marker = 'TALA_SOURCE_REFINE_SELECTED ';
  const go = spawnSync('go', ['test', '-mod=readonly', '-count=1', `-overlay=${overlay}`,
    '-run', '^Test(PilotSourceRefineSelectedRoutes|PilotSourceHierarchyCorridors|PilotSourceHierarchyFan|RefineHierarchyFanPortsGuardsTheLocalStrip|HierarchyCorridor.*|SelectedRouteCancellationAtCommitRestoresWinner)$',
    '-v', `./${layout}`, `./${layout}/internal/routing`], { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } });
  if (go.error) throw go.error;
  const lines = go.stdout.split('\n');
  assert.equal(go.status, 0, go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n'));
  const cases = lines.filter((line) => line.startsWith(marker)).map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(cases.length, 142);
  const inputs = join(scratch, 'inputs.json');
  await writeFile(inputs, JSON.stringify(cases.map(({ input }) => input)));
  const probe = spawnSync(resolve(native), ['source_refine_selected_matches_pinned_go', '--nocapture'], {
    ...options, env: { ...process.env, TALA_SOURCE_REFINE_SELECTED_INPUT: inputs },
  });
  if (probe.error) throw probe.error;
  assert.equal(probe.status, 0, probe.stderr);
  const results = probe.stdout.split('\n').filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(results.length, cases.length);
  for (const [i, { name, expected }] of cases.entries()) {
    assert.deepEqual(results[i], expected, name);
  }
  console.log(`Matched ${cases.length} pinned selected route operation orders, geometry and cancellation checks.`);
} finally {
  await rm(scratch, { recursive: true, force: true });
}
