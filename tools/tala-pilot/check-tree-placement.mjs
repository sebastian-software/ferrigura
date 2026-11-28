// Compare tree restoration at the positioned component boundary.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    trace: { type: 'string' },
    cluster: { type: 'string' },
    rust: { type: 'string' },
    ferrigura: { type: 'string' },
    write: { type: 'boolean' },
  },
});
assert(values.reference && values.trace && values.rust, 'Pass --reference, --trace and --rust.');

const options = { encoding: 'utf8', maxBuffer: 16_000_000, timeout: 60_000 };
const publishing = await readFile(
  new URL('captures/publishing-flow.measured.json', import.meta.url),
  'utf8'
);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/ordinary_trees/publishing.json',
  import.meta.url
);
const snapshot = check('Publishing Flow', publishing, 1, [5, 8, 9], false);
if (values.write) {
  await writeFile(fixture, `${JSON.stringify(snapshot, null, 2)}\n`);
} else {
  assert.deepEqual(snapshot, JSON.parse(await readFile(fixture, 'utf8')));
}
for (const seed of [2, 3]) check('Publishing Flow', publishing, seed, [5, 8, 9], false);

if (values.ferrigura) {
  for (const [name, direction, size] of [
    ['outbound-tree', 'Right', 6],
    ['downward-tree', 'Bottom', 6],
    ['upward-tree-captions', 'Top', 6],
    ['wide-tree-captions', 'Left', 15],
    ['upward-mixed-branches'],
    ['upward-mixed-captions'],
  ]) {
    const source = fileURLToPath(new URL(`fixtures/isolated-trees/${name}.mmd`, import.meta.url));
    const input = execFileSync(resolve(values.ferrigura), ['measure', source], options);
    for (const seed of [1, 2, 3]) {
      if (size) check(name, input, seed, [1, size, size - 1], false, direction);
      if (values.cluster) checkFlatPlacement(name, input, seed);
    }
  }
  for (const [name, counts, nested, direction = 'Right', groups = 1] of [
    ['scope-attached-tier', [3, 8, 11], true],
    ['scope-attached-inbound', [3, 8, 11], true],
    ['external-detached-tree', [1, 6, 5], false],
    ['scope-attached-labels', [3, 8, 11], true],
    ['scope-attached-inbound-labels', [3, 8, 11], true],
    ['external-detached-labels', [1, 6, 5], false],
    ['external-detached-upward', [1, 6, 5], false, 'Top'],
    ['external-detached-upward-labels', [1, 6, 5], false, 'Top'],
    ['ungrouped-detached', [1, 6, 5], false, 'Right', 0],
    ['ungrouped-detached-labels', [1, 6, 5], false, 'Right', 0],
    ['ungrouped-contained', [1, 6, 5], true, 'Right', 0],
    ['ungrouped-contained-labels', [1, 6, 5], true, 'Right', 0],
    ['ungrouped-nested', [1, 6, 5], true, 'Right', 0],
  ]) {
    const source = fileURLToPath(new URL(`fixtures/scoped-trees/${name}.mmd`, import.meta.url));
    const input = execFileSync(resolve(values.ferrigura), ['measure', source], options);
    for (const seed of [1, 2, 3]) {
      check(name, input, seed, counts, nested, direction);
      if (values.cluster) {
        checkCompoundPlacement(name, input, seed, groups, direction === 'Top' && seed === 2);
      }
    }
  }
}

function check(
  name,
  input,
  seed,
  [coreNodes, restoredNodes, restoredEdges],
  nested,
  direction = 'Right'
) {
  const label = `${name} seed ${seed}`;
  const flags = ['--seed', String(seed)];
  const oracle = execFileSync(resolve(values.reference), flags, { ...options, input });
  const traced = spawnSync(resolve(values.trace), flags, {
    ...options,
    input,
    env: { ...process.env, TALA_PILOT_TRACE_TREE_PLACEMENT: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, oracle, `${label}: tracing changed the pinned Go output`);
  const trace = (kind) => {
    const prefix = `TALA_PILOT_TREE_${kind} `;
    return traced.stderr
      .split('\n')
      .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  };
  const boundaries = trace('PLACEMENT');
  assert.equal(boundaries.length, 2, label);
  const [before, after] = boundaries;
  assert.equal(before.stage, 'before', label);
  assert.equal(after.stage, 'after', label);
  assert.equal(before.direction, direction, label);
  assert.equal(before.nodes[0].parent !== null, nested, label);
  assert.equal(before.nodes.length, coreNodes, label);
  assert.equal(after.nodes.length, restoredNodes, label);
  assert.equal(after.edges.length, restoredEdges, label);
  const attached = after.forest.flatMap(({ branches }) => branches.flatMap(owningOrder));
  const members = new Set(attached.map(({ id }) => id));
  assert.equal(members.size, restoredNodes - coreNodes, label);
  const trials = trace('TILE').map(({ sentinel, orientation, distance, ratio, nodes }) => ({
    sentinel,
    orientation,
    distance,
    ratio,
    positions: nodes
      .filter(({ id }) => members.has(id))
      .map(({ id, position }) => [id, position])
      .sort(([a], [b]) => (a < b ? -1 : Number(a > b))),
  }));
  assert.deepEqual(
    trials.map(({ orientation }) => orientation),
    ['Bottom', 'Top', 'Left', 'Right']
  );
  const expected = {
    nodes: after.nodes,
    edges: after.edges,
    children: after.children,
    trials,
    attachments: attached.map(({ id, orientation, edge }) => ({
      id,
      orientation,
      edge: edge.id,
      hint: edge.hint,
      percentage: edge.percentage,
    })),
  };
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--tree-placement'], {
      ...options,
      input: JSON.stringify({ graph: JSON.parse(input), seed, core: before }),
    })
  );
  assert.deepEqual(actual, expected, label);
  console.log(`${label} matched four tree trials and both orders of member restoration.`);
  return { seed, core: before, expected };
}

function observeWorkspace(input, seed, label, postRouting) {
  const flags = ['--seed', String(seed)];
  const traced = spawnSync(resolve(values.cluster), flags, {
    ...options,
    input,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1',
      ...(postRouting ? { TALA_PILOT_TRACE_POST_ROUTING: '1' } : {}),
    },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  const reference = execFileSync(resolve(values.reference), flags, { ...options, input });
  assert.equal(traced.stdout, reference, `${label}: cluster tracing changed the pinned Go output`);
  const observations = (kind) => {
    const prefix = `TALA_PILOT_${kind} `;
    return traced.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
  };
  const stages = new Map(
    observations('CLUSTER_WORKSPACE').map(({ index, workspace }) => [index, workspace])
  );
  return { stages, observations, reference };
}

function nativeWorkspace(mode, input, seed) {
  return JSON.parse(
    execFileSync(resolve(values.rust), [mode], {
      ...options,
      input: JSON.stringify({ graph: JSON.parse(input), seed }),
    })
  );
}

function checkFlatPlacement(name, input, seed) {
  const label = `${name} seed ${seed}`;
  const { stages } = observeWorkspace(input, seed, label, false);
  const { nodePlacement, cleanup, routingReady } = nativeWorkspace(
    '--ordinary-placement',
    input,
    seed
  );
  assert.deepEqual(nodePlacement, stages.get(7), `${label}: NodePlacement and owning order`);
  assert.deepEqual(cleanup, stages.get(19), `${label}: CleanupStuff`);
  assert.deepEqual(routingReady, stages.get(20), `${label}: Rescale`);
  const { selectedRoutes } = nativeWorkspace('--ordinary-tree-routing', input, seed);
  const actualRoutes = new Map(
    selectedRoutes.map(({ edge, points }) => [routingReady.edges[edge].id, points])
  );
  const expectedRoutes = new Map(stages.get(21).edges.map(({ id, route }) => [id, route]));
  assert.deepEqual(actualRoutes, expectedRoutes, `${label}: first EdgeRouting polylines`);
  console.log(
    `${label} matched absolute NodePlacement, owning order, cleanup, rescale and ${actualRoutes.size} routes.`
  );
}

function checkCompoundPlacement(name, input, seed, groups, fanWitness) {
  const label = `${name} seed ${seed}`;
  const { stages, observations, reference } = observeWorkspace(input, seed, label, true);
  const placement = stages.get(7);
  assert(placement, label);
  assert.equal(placement.clusters.length, groups, label);
  const native = (mode) => nativeWorkspace(mode, input, seed);
  assert.deepEqual(native('--grouped-compound-placement'), placement, `${label}: NodePlacement`);
  const { refinement, cleanup, routingReady } = native('--grouped-compound-refinement');
  const steps = [{ stage: 'swapStuff', nodes: refinement.nodes }, ...refinement.stages];
  assert.deepEqual(
    steps.map(({ stage }) => stage),
    [
      'swapStuff',
      'transpose',
      'alignAxes',
      'gapNormalization',
      'postGapAlignAxes',
      'optimizeClusters',
      'postClusterAlignAxes',
      'balanceSymmetry',
      'equidistance',
      'finalAlignAxes',
      'binPack',
    ]
  );
  for (const [index, { stage, nodes }] of steps.entries()) {
    const expected = stages.get(index + 8).nodes.map(({ id, position, width, height }) => ({
      id,
      ...position,
      width,
      height,
    }));
    assert.deepEqual(nodes, expected, `${label}: ${stage}`);
  }
  assert.deepEqual(cleanup, stages.get(19), `${label}: CleanupStuff`);
  assert.deepEqual(routingReady, stages.get(20), `${label}: Rescale`);
  const authored = JSON.parse(input);
  const translated = JSON.parse(
    execFileSync(resolve(values.rust), ['--translate'], { ...options, input })
  );
  const edgeNames = new Map(
    translated.edges.map(({ id }, index) => [String(id), authored.edges[index].id])
  );
  const routeStages = observations('POST_ROUTING');
  const initial = routeStages.find(({ index }) => index === 21);
  assert(initial, label);
  assert.equal(initial.routes.length, authored.edges.length, label);
  const routes = native('--grouped-compound-tree-routes');
  assert.deepEqual(
    new Map(routes.map(({ id, points }) => [id, points])),
    new Map(initial.routes.map(({ id, route }) => [edgeNames.get(id), route])),
    `${label}: EdgeRouting`
  );
  if (fanWitness) {
    const normalized = routeStages.find(({ index }) => index === 36);
    const before = new Map(normalized.routes.map(({ id, route }) => [edgeNames.get(id), route]));
    const nativeBefore = native('--compound-layout').layout.edges;
    assert.deepEqual(new Map(nativeBefore.map(({ id, points }) => [id, points])), before, label);
    const after = new Map(JSON.parse(reference).edges.map(({ id, points }) => [id, points]));
    const selected = native('--compound-layout-selected').layout.edges;
    assert.deepEqual(new Map(selected.map(({ id, points }) => [id, points])), after, label);
    assert.deepEqual(
      [...after.keys()].filter(
        (id) => JSON.stringify(before.get(id)) !== JSON.stringify(after.get(id))
      ),
      ['L_A_X_0', 'L_B_X_0'],
      `${label}: the selected fan separates the two coincident arrivals`
    );
  }
  console.log(
    `${label} matched compound NodePlacement, 11 refinements, cleanup, rescale and ${routes.length} routes.`
  );
}

function owningOrder(root) {
  const queue = [root];
  for (let index = 0; index < queue.length; index += 1) queue.push(...queue[index].children);
  return [...queue.slice(1), root];
}
