// Observe Go's measured cluster lifecycle and compare the native collapse.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { parseArgs } from 'node:util';

import { measured } from './fixtures/selected-orientation.mjs';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    trace: { type: 'string' },
    rust: { type: 'string' },
    write: { type: 'boolean' },
  },
});
assert(values.reference && values.trace && values.rust, 'Pass --reference, --trace and --rust.');
const options = { encoding: 'utf8', maxBuffer: 16_000_000, timeout: 60_000 };
const input = await readFile(
  new URL('captures/publishing-flow.measured.json', import.meta.url),
  'utf8'
);
const expectedFinal = execFileSync(resolve(values.reference), ['--default'], { ...options, input });
const traced = spawnSync(resolve(values.trace), ['--default'], {
  ...options,
  input,
  env: { ...process.env, TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1' },
});
assert.ifError(traced.error);
assert.equal(traced.status, 0, traced.stderr);
assert.equal(traced.stdout, expectedFinal, 'Tracing changed the pinned default Go output.');
const prefix = 'TALA_PILOT_CLUSTER_WORKSPACE ';
const records = traced.stderr
  .split('\n')
  .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));

const snapshots = [];
const cleanupSnapshots = [];
for (const seed of [1, 2, 3]) {
  const stages = records.filter((record) => record.seed === seed).sort((a, b) => a.index - b.index);
  const before = unique(stages, 'PreprocessTrees');
  const collapsed = unique(stages, 'PreprocessClusters');
  const placed = unique(stages, 'NodePlacement');
  const [packed, routedPack] = stages.filter(({ stage }) => stage === 'BinPack');
  const expanded = unique(stages, 'CleanupStuff');
  const rescaled = unique(stages, 'Rescale');
  const [routed] = stages.filter(({ stage }) => stage === 'EdgeRouting');
  assert.equal(stages.length, 23, `Seed ${seed}: incomplete cluster lifecycle trace`);
  assert.equal(before.workspace.nodes.length, 6);
  assert.equal(collapsed.workspace.nodes.length, 5);
  assert.equal(placed.workspace.nodes.length, 8);
  assert.equal(packed.workspace.nodes.length, 8);
  assert.equal(expanded.workspace.nodes.length, 9);
  assert.equal(rescaled.workspace.nodes.length, 9);
  assert.equal(routed.workspace.edges.filter(({ route }) => route.length !== 0).length, 9);
  assert(
    packed.index < expanded.index &&
      expanded.index < rescaled.index &&
      rescaled.index < routed.index &&
      routed.index < routedPack.index
  );
  const [cluster] = collapsed.workspace.clusters;
  assert.equal(cluster.abductions.length, 4);
  assert.equal(
    expanded.workspace.nodes.some(({ id }) => id === cluster.vessel.id),
    false
  );
  for (const { id, originalSource, originalTarget } of cluster.abductions) {
    const edge = expanded.workspace.edges.find((candidate) => candidate.id === id);
    assert(edge);
    if (originalSource !== null) assert.equal(edge.source, originalSource);
    if (originalTarget !== null) assert.equal(edge.target, originalTarget);
  }

  const actual = execFileSync(resolve(values.rust), ['--cluster-workspace'], {
    ...options,
    input: JSON.stringify({ graph: JSON.parse(input), seed }),
  });
  assert.deepEqual(JSON.parse(actual), collapsed.workspace, `Seed ${seed}: collapsed workspace`);
  snapshots.push({ seed, workspace: collapsed.workspace });

  const cleanup = execFileSync(resolve(values.rust), ['--cluster-cleanup'], {
    ...options,
    input: JSON.stringify({ graph: JSON.parse(input), seed, placed: packed.workspace }),
  });
  assert.deepEqual(JSON.parse(cleanup), expanded.workspace, `Seed ${seed}: restored workspace`);
  cleanupSnapshots.push({ seed, placed: packed.workspace, expanded: expanded.workspace });
  console.log(
    `Seed ${seed} matched vessel ${cluster.vessel.id}, member and incidence order, and the collapse and restoration of ${cluster.abductions.length} endpoints.`
  );
}
assert.equal(records.length, 69, 'Expected all three default seed traces.');
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/cluster_workspace/publishing.json',
  import.meta.url
);
const cleanupFixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/cluster_workspace/publishing-cleanup.json',
  import.meta.url
);
if (values.write) {
  await writeFile(fixture, `${JSON.stringify(snapshots, null, 2)}\n`);
  // Each seed is compared live. Keep the first positioned replay in the crate tests.
  await writeFile(cleanupFixture, `${JSON.stringify(cleanupSnapshots[0], null, 2)}\n`);
} else {
  assert.deepEqual(snapshots, JSON.parse(await readFile(fixture, 'utf8')));
  assert.deepEqual(cleanupSnapshots[0], JSON.parse(await readFile(cleanupFixture, 'utf8')));
}

const rootGrouped = JSON.parse(
  await readFile(new URL('fixtures/compound-clusters.json', import.meta.url), 'utf8')
).map((fixture) => ({ name: fixture.name, graph: measured(fixture), nested: false }));
const nestedGrouped = await Promise.all(
  ['with-inner-frame', 'with-outer-cycle', 'with-labeled-inner-frame'].map(async (name) => {
    const input = await readFile(
      new URL(`fixtures/nested-clusters/${name}.measured.json`, import.meta.url),
      'utf8'
    );
    return { name, graph: JSON.parse(input), nested: true };
  })
);
let groupedSeeds = 0;
let refinements = 0;
for (const fixture of [...rootGrouped, ...nestedGrouped]) {
  const { graph } = fixture;
  const input = JSON.stringify(graph);
  const traced = spawnSync(resolve(values.trace), ['--default'], {
    ...options,
    input,
    env: { ...process.env, TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(
    traced.stdout,
    execFileSync(resolve(values.reference), ['--default'], { ...options, input }),
    fixture.name
  );
  if (!fixture.nested) {
    const geometry = ({ nodes, edges }) => ({
      nodes,
      edges: edges.map(({ id, points, label }) => ({ id, points, label: label ?? null })),
    });
    const nativeLayout = JSON.parse(
      execFileSync(resolve(values.rust), ['--layout'], { ...options, input })
    );
    assert.deepEqual(
      geometry(nativeLayout),
      geometry(JSON.parse(traced.stdout)),
      `${fixture.name}: public layout`
    );
  }
  const records = traced.stderr
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  for (const seed of [1, 2, 3]) {
    // The preferred seed can be replayed with a different orientation. The
    // standalone Rust checkpoints run the first attempt for each seed.
    const byStage = new Map();
    for (const { seed: capturedSeed, index, workspace } of records) {
      if (capturedSeed === seed && !byStage.has(index)) byStage.set(index, workspace);
    }
    const placed = byStage.get(7);
    assert.equal(placed.clusters.length, 1, fixture.name);
    assert.equal(placed.clusters[0].container !== null, fixture.nested, fixture.name);
    const actual = execFileSync(resolve(values.rust), ['--grouped-compound-placement'], {
      ...options,
      input: JSON.stringify({ graph, seed }),
    });
    assert.deepEqual(JSON.parse(actual), placed, `${fixture.name}: NodePlacement seed ${seed}`);
    const result = JSON.parse(
      execFileSync(resolve(values.rust), ['--grouped-compound-refinement'], {
        ...options,
        input: JSON.stringify({ graph, seed }),
      })
    );
    const stages = [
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
    ];
    for (const [i, stage] of stages.entries()) {
      const nodes =
        i === 0
          ? result.refinement.nodes
          : result.refinement.stages.find((snapshot) => snapshot.stage === stage)?.nodes;
      const expected = byStage
        .get(i + 8)
        .nodes.map(({ id, position, width, height }) => ({ id, ...position, width, height }));
      const byID = (list) => list.toSorted((a, b) => a.id.localeCompare(b.id));
      assert.deepEqual(byID(nodes), byID(expected), `${fixture.name}: ${stage} seed ${seed}`);
      refinements++;
    }
    assert.deepEqual(result.cleanup, byStage.get(19), `${fixture.name}: CleanupStuff seed ${seed}`);
    assert.deepEqual(result.routingReady, byStage.get(20), `${fixture.name}: Rescale seed ${seed}`);
    groupedSeeds++;
  }
}
console.log(
  `Matched ${rootGrouped.length} public layouts, ${groupedSeeds} grouped compound workspaces and ${refinements} refinement stages against pinned Go.`
);

function unique(records, stage) {
  const found = records.filter((record) => record.stage === stage);
  assert.equal(found.length, 1, `Expected one ${stage} stage per seed.`);
  return found[0];
}
