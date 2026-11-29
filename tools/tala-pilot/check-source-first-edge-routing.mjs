// Compare measured native and Go seeds at a selected routing pipeline boundary.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const {
  positionals: [checkout, native],
  values,
} = parseArgs({
  allowPositionals: true,
  options: {
    'allow-pending-native-routing': { type: 'boolean' },
    'through-straight-fallback': { type: 'boolean' },
    'through-cluster-branching': { type: 'boolean' },
    'through-shape-border': { type: 'boolean' },
    'through-reorder-duplicates': { type: 'boolean' },
    'through-label-placement': { type: 'boolean' },
    'through-nudge': { type: 'boolean' },
    'through-shortcut': { type: 'boolean' },
    'through-normalize': { type: 'boolean' },
    fixture: { type: 'string', multiple: true },
    'measure-with': { type: 'string' },
  },
});
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const boundaries = [
  ['through-straight-fallback', 'StraightEdgesFallback'],
  ['through-cluster-branching', 'FixClusterEdgeBranching'],
  ['through-shape-border', 'TraceEdgesToShapeBorder'],
  ['through-reorder-duplicates', 'ReorderDuplicates'],
  ['through-label-placement', 'PlaceLabels'],
  ['through-nudge', 'NudgeEdgeChannels'],
  ['through-shortcut', 'ShortcutEdgeRoutes'],
  ['through-normalize', 'Normalize'],
].filter(([option]) => values[option]);
assert(boundaries.length <= 1, 'Choose one final routing boundary.');
const through = boundaries[0]?.[1] ?? null;
const finalBoundary = through ?? 'after';
const root = resolve(checkout);
const options = { cwd: root, encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(
  execFileSync('git', ['status', '--porcelain', '--untracked-files=all'], options),
  '',
  'The D2 checkout must be clean.'
);

const fixtures = await loadFixtures();
assert(fixtures.size > 0, 'No flowchart fixtures');
if (values.fixture) assert.equal(fixtures.size, values.fixture.length, 'Select each fixture once.');

async function loadFixtures() {
  if (values['measure-with']) {
    const directory = fileURLToPath(new URL('fixtures/', import.meta.url));
    const available = (await readdir(directory, { recursive: true }))
      .filter((name) => name.endsWith('.mmd'))
      .sort();
    const cases = values.fixture ?? available;
    const measure = resolve(values['measure-with']);
    return new Map(
      cases.map((name) => {
        assert(available.includes(name), `Unknown flowchart fixture ${name}.`);
        const input = execFileSync(measure, ['measure', join(directory, name)], options);
        return [name, JSON.parse(input)];
      })
    );
  }

  const read = async (name) =>
    JSON.parse(await readFile(new URL(`captures/${name}.measured.json`, import.meta.url), 'utf8'));
  const parallel = await read('native-parallel');
  const observatory = await read('observatory-services');
  const first = parallel.edges[0];
  const cycle = observatory.edges.slice(0, 5);
  const cycleNodes = new Set(cycle.flatMap((edge) => [edge.source, edge.target]));
  const fixtures = new Map([
    ['pair', { ...parallel, edges: [first] }],
    [
      'source-only-arrow',
      { ...parallel, edges: [{ ...first, sourceArrow: true, targetArrow: false }] },
    ],
    ['parallel', parallel],
    [
      'cycle',
      {
        ...observatory,
        nodes: observatory.nodes.filter((node) => cycleNodes.has(node.id)),
        edges: cycle,
      },
    ],
    ['observatory', observatory],
    ['service-mesh', await read('service-mesh')],
  ]);
  const defaultCaptures = [
    'native-boundary',
    'library-architecture',
    'publishing-flow',
    'native-loop',
    'workshop-edges',
  ];
  const names = values.fixture ?? [...fixtures.keys(), ...defaultCaptures];
  for (const name of names) {
    if (!fixtures.has(name)) {
      assert.match(name, /^[a-z0-9]+(?:-[a-z0-9]+)*$/, 'Use a named measured capture.');
      fixtures.set(name, await read(name));
    }
  }
  return new Map(names.map((name) => [name, fixtures.get(name)]));
}
const scratch = await mkdtemp(join(tmpdir(), 'ferrigura-first-edge-routing-'));
const results = [];
try {
  execFileSync(
    process.execPath,
    [
      fileURLToPath(new URL('trace-overlay.mjs', import.meta.url)),
      root,
      scratch,
      'first-edge-routing',
    ],
    options
  );
  const reference = join(scratch, 'reference');
  execFileSync(
    'go',
    [
      'build',
      '-mod=readonly',
      '-trimpath',
      `-overlay=${join(scratch, 'overlay.json')}`,
      '-o',
      reference,
      fileURLToPath(new URL('reference/main.go', import.meta.url)),
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off', GOTOOLCHAIN: 'local' } }
  );
  for (const [name, input] of fixtures) {
    for (const seed of [1, 2, 3]) {
      try {
        const expected = observeReference(reference, input, seed);
        const actual = JSON.parse(
          execFileSync(resolve(native), ['--source-first-edge-routing'], {
            ...options,
            input: JSON.stringify({ graph: input, seed, through }),
          })
        );
        assert.deepEqual(actual.before, expected.before, `${name}/${seed}: Rescale geometry`);
        if (actual.status === 'pendingNativeRouting') {
          assert.equal(actual.after, null);
          results.push({ name, seed, status: 'pending-native-routing' });
        } else {
          assert.equal(actual.status, 'routed');
          assert.deepEqual(
            actual.after,
            expected.after,
            `${name}/${seed}: ${finalBoundary} geometry`
          );
          assert.deepEqual(
            actual.selections,
            expected.selections,
            `${name}/${seed}: selected component ports, flavor and cost`
          );
          results.push({ name, seed, status: 'routed' });
        }
      } catch (error) {
        results.push({ name, seed, status: 'mismatch', detail: error.message });
      }
    }
  }
} finally {
  await rm(scratch, { recursive: true, force: true });
}

for (const { name, seed, status, detail } of results) {
  console.log(`${name}/${seed}: ${status}`);
  if (detail) console.log(detail);
}
const exact = results.filter(({ status }) => status === 'routed').length;
const pending = results.filter(({ status }) => status === 'pending-native-routing').length;
const phase = through ? `routes through ${through}` : 'first routes';
console.log(
  `${exact}/${results.length} exact ${phase}, ${pending} exact Rescale with native routing pending.`
);
if (exact + (values['allow-pending-native-routing'] ? pending : 0) !== results.length) {
  process.exitCode = 1;
}

function observeReference(binary, graph, seed) {
  const state = [];
  // The stock explicit-seed pipeline runs before any optional selected-seed trials.
  // Capture the first complete pair from that run, including actual winner evidence.
  const selections = [];
  const open = spawnSync(binary, ['--seed', String(seed)], {
    ...options,
    input: JSON.stringify(graph),
    env: {
      ...process.env,
      TALA_PILOT_FIRST_EDGE_ROUTING: '1',
      TALA_PILOT_ROUTING_THROUGH: through ?? '',
    },
  });
  assert.ifError(open.error);
  assert.equal(open.status, 0, open.stderr);
  for (const line of open.stderr.split('\n')) {
    const geometryPrefix = 'TALA_FIRST_EDGE_ROUTING ';
    const selectionPrefix = 'TALA_FIRST_EDGE_SELECTION ';
    if (line.startsWith(geometryPrefix)) {
      const {
        boundary,
        seed: observed,
        ...geometry
      } = JSON.parse(line.slice(geometryPrefix.length));
      assert.equal(observed, seed);
      state.push({ boundary, geometry });
      if (boundary === finalBoundary) break;
    } else if (state.length > 0 && line.startsWith(selectionPrefix)) {
      selections.push(JSON.parse(line.slice(selectionPrefix.length)));
    }
  }
  assert.deepEqual(
    state.map(({ boundary }) => boundary),
    through ? ['before', 'after', through] : ['before', 'after']
  );
  if (state[1].geometry.edges.length > 0) {
    assert(selections.length > 0, 'No real connected subgraph was routed by the Go seed.');
  }
  for (const edge of state[1].geometry.edges) {
    assert(
      edge.ports && edge.points.length >= 2,
      `Go's first EdgeRouting left edge ${edge.id} unrouted.`
    );
  }
  return { before: state[0].geometry, after: state.at(-1).geometry, selections };
}
