// Compare the pinned post-routing stages and the native ordinary tree balance.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    trace: { type: 'string' },
    ferrigura: { type: 'string' },
    rust: { type: 'string' },
  },
});
assert(values.reference && values.trace && values.rust);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
const expectedOrder = [
  'EdgeRouting',
  'Crosshatch',
  'Dejitter',
  'EdgeRouting',
  'SimplifyEdgeRoutes',
  'SwapEdgePorts',
  'StraightEdgesFallback',
  'BalanceEdgeSegments',
  'FixClusterEdgeBranching',
  'TraceEdgesToShapeBorder',
  'ReorderDuplicates',
  'BinPack',
  'PlaceLabels',
  'NudgeEdgeChannels',
  'ShortcutEdgeRoutes',
  'Normalize',
];

// The third argument says whether Go's Dejitter stage moves a node of the
// measured graph.
check(
  'Publishing Flow',
  await readFile(new URL('captures/publishing-flow.measured.json', import.meta.url), 'utf8'),
  true
);
if (values.ferrigura) {
  for (const [name, file, moves] of [
    ['Billing Review', 'billing-review.mmd', false],
    ['Wide Branch', 'wide-branch.mmd', true],
    ['Artifact Distribution', 'artifact-distribution.mmd', true],
    ['Long Prefix', 'long-prefix.mmd', true],
    ['Vertical Cluster', 'vertical-cluster.mmd', false],
    ['Cross Review', 'cross-review.mmd', false],
    ['Right-to-Left Cluster', 'right-to-left-cluster.mmd', true],
  ]) {
    const source = fileURLToPath(new URL(`corpus/${file}`, import.meta.url));
    const measured = execFileSync(resolve(values.ferrigura), ['measure', source], options);
    check(name, measured, moves);
  }
}

function check(name, input, moves = false) {
  const graph = JSON.parse(input);
  const baseline = execFileSync(resolve(values.reference), ['--default'], { ...options, input });
  const traced = spawnSync(resolve(values.trace), ['--default'], {
    ...options,
    input,
    env: { ...process.env, TALA_PILOT_TRACE_POST_ROUTING: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, baseline, 'The post-routing overlay changed the default result.');
  const prefix = 'TALA_PILOT_POST_ROUTING ';
  const records = traced.stderr
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(records.length, 48);

  for (const seed of [1, 2, 3]) {
    const sequence = records
      .filter((record) => record.seed === seed)
      .sort((a, b) => a.index - b.index);
    assert.deepEqual(
      sequence.map(({ stage }) => stage),
      expectedOrder
    );
    const first = sequence[0];
    const dejitter = sequence[2];
    const rerouted = sequence[3];
    const balanced = sequence[7];
    const rejoined = sequence[8];
    const labeled = sequence[12];
    const last = sequence[15];
    const run = (mode, input) =>
      JSON.parse(
        execFileSync(resolve(values.rust), mode, { ...options, input: JSON.stringify(input) })
      );
    const { routingReady } = run(['--ordinary-placement'], { graph, seed });
    const {
      selectedRoutes,
      dejitteredNodes,
      dejitteredRoutes,
      routedAgain,
      balancedRoutes,
      rejoinedRoutes,
    } = run(['--ordinary-tree-routing'], {
      graph,
      seed,
    });
    const placed = ({ id, position, width, height }) => ({ id, position, width, height });
    assert.deepEqual(routingReady.nodes.map(placed), first.nodes.map(placed));
    if (moves) assert.notDeepEqual(dejitter.nodes, first.nodes);
    else assert.deepEqual(dejitter.nodes, first.nodes);
    assert.deepEqual(
      dejitteredNodes,
      dejitter.nodes.map(({ id, position, width, height }) => ({ id, ...position, width, height })),
      `Seed ${seed}: Dejitter bodies`
    );
    const nativePaths = (routes) =>
      routes
        .toSorted((a, b) => a.edge - b.edge)
        .map(({ edge, points }) => {
          const { id, source, target } = routingReady.edges[edge];
          return { id, source, target, route: points };
        });
    assert.deepEqual(nativePaths(selectedRoutes), first.routes, `Seed ${seed}: first EdgeRouting`);
    assert.deepEqual(
      nativePaths(dejitteredRoutes),
      dejitter.routes,
      `Seed ${seed}: Dejitter paths`
    );
    assert.deepEqual(nativePaths(routedAgain), rerouted.routes, `Seed ${seed}: second EdgeRouting`);
    assert.deepEqual(
      nativePaths(balancedRoutes),
      balanced.routes,
      `Seed ${seed}: BalanceEdgeSegments`
    );
    assert.deepEqual(
      nativePaths(rejoinedRoutes),
      rejoined.routes,
      `Seed ${seed}: FixClusterEdgeBranching`
    );
    for (const stage of sequence.slice(0, 15)) {
      assert.deepEqual(
        stage.nodes,
        (stage.index < dejitter.index ? first : dejitter).nodes,
        `Seed ${seed}: ${stage.stage} bodies`
      );
      const paths = [first, dejitter, rerouted, balanced, rejoined].findLast(
        ({ index }) => index <= stage.index
      );
      assert.deepEqual(stage.routes, paths.routes, `Seed ${seed}: ${stage.stage} routes`);
      assert.deepEqual(stage.edgeLabels, [], `Seed ${seed}: ${stage.stage} edge captions`);
      assert.deepEqual(
        stage.nodeLabels,
        stage.index < labeled.index ? [] : labeled.nodeLabels,
        `Seed ${seed}: ${stage.stage} node captions`
      );
    }
    assert.equal(labeled.nodeLabels.length, graph.nodes.length);
    assert.deepEqual(last.edgeLabels, []);
    assert.deepEqual(
      last.nodeLabels.map(({ position }) => position),
      Array(graph.nodes.length).fill('INSIDE_MIDDLE_CENTER')
    );

    // The native normalization algorithm consumes only Rust-produced bodies
    // and balanced routes. No Go trace geometry is passed into the engine.
    const normalized = run([], {
      fixed: false,
      nodes: dejitteredNodes.map(({ id, x, y }) => ({ id: Number(id), top_left: { x, y } })),
      edges: nativePaths(rejoinedRoutes).map(({ id, route }) => ({
        id: Number(id),
        points: route,
        label_top_left: null,
      })),
    });
    assert.deepEqual(
      normalized.nodes,
      last.nodes.map(({ id, position: top_left }) => ({ id: Number(id), top_left }))
    );
    assert.deepEqual(
      normalized.edges,
      last.routes.map(({ id, route: points }) => ({ id: Number(id), points, label_top_left: null }))
    );
    console.log(
      `${name}, seed ${seed} matched all ${graph.edges.length} selected, balanced and normalized routes.`
    );
  }
}
