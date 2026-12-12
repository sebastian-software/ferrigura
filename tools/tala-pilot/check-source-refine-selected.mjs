// Run the selected route controller against the pinned Go implementation.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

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
  const entry =
    'func refineSelectedRoutes(ctx context.Context, g *layoutgraph.Graph) (err error) {';
  assert.equal(original.split(entry).length, 2);
  original = original.replace(
    entry,
    entry +
      `
    observePublicSelectedRoutes(g, "before")
    defer observePublicSelectedRoutes(g, "final")
  `
  );
  for (const [name, call] of [
    ['HierarchyCorridors', 'if err := routing.RefineHierarchyCorridors'],
    ['HierarchyFanPorts', 'if err := routing.RefineHierarchyFanPorts'],
    ['OrdinaryLabelRoutes', 'if err := routing.RefineOrdinaryLabelRoutes'],
    ['OrdinaryDetours', 'if err := routing.RefineOrdinaryDetours'],
    ['OrdinaryFanLanes', 'if err := routing.RefineOrdinaryFanLanes'],
    ['LabeledLanes', 'routing.RefineLabeledLanes(g)'],
  ]) {
    assert.equal(original.split(call).length, 2);
    original = original.replace(
      call,
      `if observer, ok := ctx.(interface{ SelectedRefinement(string) }); ok {
      observer.SelectedRefinement("${name}")
    }
    ${call}`
    );
    const bodyStart = original.indexOf(call);
    const blockEnd =
      name === 'LabeledLanes'
        ? bodyStart + call.length
        : original.indexOf('\n\t\t}', bodyStart) + '\n\t\t}'.length;
    assert(blockEnd > bodyStart);
    original =
      original.slice(0, blockEnd) +
      `\nobservePublicSelectedRoutes(g, "${name}")` +
      original.slice(blockEnd);
  }
  const observed = join(scratch, 'selected_routes.go');
  await writeFile(observed, original);
  const replacements = { [source]: observed };
  for (const [owner, filename, fixture] of [
    [layout, 'ferrigura_refine_selected_test.go', 'trace-source-refine-selected-test.go.txt'],
    [layout, 'ferrigura_refine_selected_public.go', 'trace-source-refine-selected-public.go.txt'],
    [
      layout + '/internal/labeling',
      'ferrigura_label_fixture.go',
      'trace-source-place-labels-observer.go.txt',
    ],
  ]) {
    const destination = join(scratch, filename);
    await copyFile(new URL(fixture, import.meta.url), destination);
    replacements[join(root, owner, filename)] = destination;
  }
  const overlay = join(scratch, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: replacements }));
  const marker = 'TALA_SOURCE_REFINE_SELECTED ';
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^Test(PilotSourceRefineSelectedRoutes|PilotSourceHierarchyCorridors|PilotSourceHierarchyFan|PilotSourceOrdinaryDetours|PilotSourceOrdinaryLabels|PilotSourceOrdinaryFan|OrdinaryFanLanes|LabelRepairCannotWorsenAnotherOverlap|OrdinaryDetour.*|RefineHierarchyFanPortsGuardsTheLocalStrip|HierarchyCorridor.*|SelectedRouteCancellationAtCommitRestoresWinner)$',
      '-v',
      `./${layout}`,
      `./${layout}/internal/routing`,
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n')
  );
  const cases = lines
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(cases.length, 286);
  async function nativeObservations(scenarios) {
    const inputs = join(scratch, 'inputs.json');
    await writeFile(inputs, JSON.stringify(scenarios));
    const probe = spawnSync(
      resolve(native),
      ['source_refine_selected_matches_pinned_go', '--nocapture', '--ignored'],
      {
        ...options,
        env: { ...process.env, TALA_SOURCE_REFINE_SELECTED_INPUT: inputs },
      }
    );
    if (probe.error) throw probe.error;
    assert.equal(probe.status, 0, probe.stderr);
    return probe.stdout
      .split('\n')
      .filter((line) => line.startsWith(marker))
      .map((line) => JSON.parse(line.slice(marker.length)));
  }
  const results = await nativeObservations(cases.map(({ input }) => input));
  assert.equal(results.length, cases.length);
  for (const [i, { name, expected }] of cases.entries()) {
    assert.deepEqual(results[i], expected, name);
  }
  console.log(
    `Matched ${cases.length} pinned selected route operation orders, geometry and cancellation checks.`
  );
  const referencePath = join(scratch, 'selected-reference');
  const referenceSource = fileURLToPath(new URL('reference/main.go', import.meta.url));
  execFileSync(
    'go',
    ['build', '-mod=readonly', `-overlay=${overlay}`, '-o', referencePath, referenceSource],
    {
      ...options,
      env: { ...process.env, GOFLAGS: '', GOWORK: 'off' },
    }
  );
  const measured = await readFile(
    new URL(
      'fixtures/disconnected-compounds/detached-labeled-cycles.measured.json',
      import.meta.url
    )
  );
  const publicRun = spawnSync(referencePath, ['--seed', '2'], {
    ...options,
    input: measured,
    env: { ...process.env, TALA_OBSERVE_PUBLIC_SELECTED: '1' },
  });
  if (publicRun.error) throw publicRun.error;
  assert.equal(publicRun.status, 0, publicRun.stderr);
  const publicMarker = 'TALA_PUBLIC_SELECTED ';
  const publicStages = publicRun.stderr
    .split('\n')
    .filter((line) => line.startsWith(publicMarker))
    .map((line) => JSON.parse(line.slice(publicMarker.length)));
  assert.deepEqual(
    publicStages.map(({ phase }) => phase),
    ['before', 'OrdinaryLabelRoutes', 'OrdinaryDetours', 'OrdinaryFanLanes', 'final']
  );
  const before = publicStages[0];
  const after = publicStages.at(-1);
  const earlier = before.fixture.graph.edges.find(({ id }) => id === 2370095485);
  const changed = after.fixture.graph.edges.find(({ id }) => id === 2370095485);
  assert.equal(earlier.route[1].x, 0);
  assert.equal(changed.route[1].x, 84);
  const numeric = new DataView(new ArrayBuffer(8));
  const bits = (value) => {
    numeric.setFloat64(0, value);
    return numeric.getBigUint64(0).toString(16).padStart(16, '0');
  };
  const [publicNative] = await nativeObservations([before]);
  assert.equal(publicNative.status, 'ok');
  assert.deepEqual(
    publicNative.operations,
    publicStages.slice(1, -1).map(({ phase }) => phase)
  );
  assert.deepEqual(
    publicNative.routes,
    after.fixture.graph.edges.map(({ route }) => route.map(({ x, y }) => [bits(x), bits(y)]))
  );
  assert.deepEqual(publicNative.capacities, after.routeCaps);
  console.log('Matched the selected Go routes for detached-labeled-cycles at seed 2.');
} finally {
  await rm(scratch, { recursive: true, force: true });
}
