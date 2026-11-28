// Compare the native placement chain from measured Mermaid to routing-ready TALA.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    cluster: { type: 'string' },
    tree: { type: 'string' },
    ferrigura: { type: 'string' },
    rust: { type: 'string' },
  },
});
assert(values.reference && values.cluster && values.tree && values.rust);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
const input = await readFile(
  new URL('captures/publishing-flow.measured.json', import.meta.url),
  'utf8'
);
const graph = JSON.parse(input);
const baseline = execFileSync(resolve(values.reference), ['--default'], { ...options, input });
const cluster = observations(values.cluster, 'CLUSTER_WORKSPACE');
const tree = observations(values.tree, 'TREE_PLACEMENT');
assert.equal(cluster.length, 69);
assert.equal(tree.length, 6);

const refinementIndexes = {
  swapStuff: 8,
  transpose: 9,
  alignAxes: 10,
  gapNormalization: 11,
  postGapAlignAxes: 12,
  optimizeClusters: 13,
  postClusterAlignAxes: 14,
  balanceSymmetry: 15,
  equidistance: 16,
  finalAlignAxes: 17,
  binPack: 18,
};

for (const seed of [1, 2, 3]) {
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--ordinary-placement'], {
      ...options,
      input: JSON.stringify({ graph, seed }),
    })
  );
  const stages = new Map(
    cluster
      .filter((record) => record.seed === seed)
      .map(({ index, workspace }) => [index, workspace])
  );
  assert.equal(stages.size, 23);
  const [{ vessel }] = stages.get(5).clusters;
  const boundaries = tree.filter((stage) => stage.nodes.some(({ id }) => id === vessel.id));
  const before = boundaries.find(({ stage }) => stage === 'before');
  const after = boundaries.find(({ stage }) => stage === 'after');
  assert(before && after && boundaries.length === 2);
  // The local annealing search can end at a different origin. The same
  // translation must account for every body before and after adding trees.
  const locallyPlaced = actual.beforeTrees.nodes[0].position;
  const referenceOrigin = before.nodes[0].position;
  const offset = {
    x: locallyPlaced.x - referenceOrigin.x,
    y: locallyPlaced.y - referenceOrigin.y,
  };
  compareLocal(actual.beforeTrees, before, offset);
  compareLocal(actual.afterTrees, after, offset);
  assert.deepEqual(
    actual.attachments,
    after.forest.flatMap(({ branches }) =>
      branches.flatMap((root) => {
        const pending = [root];
        for (let index = 0; index < pending.length; index++) {
          pending.push(...pending[index].children);
        }
        return [...pending.slice(1), root].map(({ id: node, orientation, edge }) => ({
          node,
          orientation,
          edge: edge.id,
          hint: edge.hint,
          percentage: edge.percentage,
        }));
      })
    )
  );
  assert.deepEqual(actual.nodePlacement, stages.get(7), `Seed ${seed}: absolute NodePlacement`);
  assert.deepEqual(
    actual.refinement.map(({ stage }) => stage),
    Object.keys(refinementIndexes)
  );
  for (const { stage, nodes } of actual.refinement) {
    assert.deepEqual(
      nodes,
      stages.get(refinementIndexes[stage]).nodes.map(({ id, position, width, height }) => ({
        id,
        ...position,
        width,
        height,
      })),
      `Seed ${seed}: ${stage}`
    );
  }
  assert.deepEqual(stages.get(13), stages.get(12));
  assert.deepEqual(stages.get(14), stages.get(13));
  assert.deepEqual(actual.cleanup, stages.get(19), `Seed ${seed}: absolute CleanupStuff`);
  assert.deepEqual(actual.routingReady, stages.get(20), `Seed ${seed}: absolute Rescale`);
  console.log(
    `Seed ${seed} matched packed placements, refinements and the routing-ready workspace.`
  );
}

if (values.ferrigura) {
  const source = fileURLToPath(new URL('corpus/cross-review.mmd', import.meta.url));
  const measured = execFileSync(resolve(values.ferrigura), ['measure', source], options);
  const referenceOutput = execFileSync(resolve(values.reference), ['--default'], {
    ...options,
    input: measured,
  });
  const records = observations(values.cluster, 'CLUSTER_WORKSPACE', measured, referenceOutput);
  assert.equal(records.length, 69);
  for (const seed of [1, 2, 3]) {
    const stages = new Map(
      records
        .filter((record) => record.seed === seed)
        .map(({ index, workspace }) => [index, workspace])
    );
    assert.equal(stages.size, 23);
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--ordinary-placement'], {
        ...options,
        input: JSON.stringify({ graph: JSON.parse(measured), seed }),
      })
    );
    for (const stage of Object.keys(refinementIndexes)) {
      const captured = stages.get(refinementIndexes[stage]);
      const snapshot = actual.refinement.find((entry) => entry.stage === stage);
      assert.deepEqual(
        snapshot.nodes,
        captured.nodes.map(({ id, position, width, height }) => ({
          id,
          ...position,
          width,
          height,
        })),
        `Cross Review seed ${seed}: ${stage}`
      );
    }
    assert.deepEqual(
      actual.nodePlacement,
      stages.get(7),
      `Cross Review seed ${seed}: NodePlacement`
    );
    assert.deepEqual(actual.cleanup, stages.get(19), `Cross Review seed ${seed}: CleanupStuff`);
    assert.deepEqual(actual.routingReady, stages.get(20), `Cross Review seed ${seed}: Rescale`);
    if (seed === 3) {
      const [before] = stages.get(12).clusters;
      const [after] = stages.get(13).clusters;
      assert.equal(after.arrangement, before.arrangement);
      assert.notDeepEqual(after.vessel.position, before.vessel.position);
    }
  }
  console.log(
    'Cross Review matched packed placement, refinements and routing-ready geometry for all three seeds.'
  );
}

function observations(program, kind, measured = input, referenceOutput = baseline) {
  const traced = spawnSync(resolve(program), ['--default'], {
    ...options,
    input: measured,
    env: { ...process.env, [`TALA_PILOT_TRACE_${kind}`]: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(
    traced.stdout,
    referenceOutput,
    `The ${kind} trace changed the pinned default output.`
  );
  const prefix = `TALA_PILOT_${kind} `;
  return traced.stderr
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
}

function compareLocal(actual, expected, offset) {
  const nodes = actual.nodes.map(({ position, ...node }) => ({
    ...node,
    position: { x: position.x - offset.x, y: position.y - offset.y },
    near: [],
  }));
  assert.deepEqual(nodes, expected.nodes, expected.stage);
  assert.deepEqual(
    actual.edges.map(({ id, source, target }) => ({ id, source, target })),
    expected.edges.map(({ id, source, target }) => ({ id, source, target })),
    expected.stage
  );
  assert.deepEqual(actual.containers, [{ id: null, children: expected.children }]);
}
