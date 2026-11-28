// Replay Go's PlaceLabels stage on positioned compounds with restored clusters.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

import { measured } from './fixtures/selected-orientation.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && tracedReference && rust, 'Pass the Go, traced Go and Rust executables.');
const fixtures = JSON.parse(
  await readFile(new URL('fixtures/compound-clusters.json', import.meta.url), 'utf8')
);
const clusterEdges = new Map([
  ['branched-root-leaf-cluster', [7, 8, 15, 16, 19, 20]],
  ['mirrored-root-cluster-swap', [7, 8, 15, 16, 19, 20]],
  ['parallel-root-cluster-arrows', [4, 7, 10, 11, 13, 16]],
  ['frame-connected-to-restored-cluster', [4, 5, 6, 9, 10, 11]],
  ['shared-endpoints-on-both-sides-of-cluster', [4, 5, 6, 7, 8, 9, 13, 14]],
]);
let attempts = 0;
let edgeCaptions = 0;
let unlocked = 0;
for (const fixture of fixtures) {
  const candidates = clusterEdges.get(fixture.name);
  assert(candidates, fixture.name);
  for (const selected of [candidates, candidates.slice(0, 1), candidates.slice(1, 2)]) {
    const graph = measured(fixture);
    for (const [index, edge] of selected.entries()) {
      Object.assign(graph.edges[edge], {
        label: `event ${index}`,
        labelWidth: 41 + 2 * index,
        labelHeight: 18,
      });
    }
    const options = {
      input: JSON.stringify(graph),
      encoding: 'utf8',
      timeout: 60_000,
      maxBuffer: 64_000_000,
    };
    const canonical = JSON.parse(execFileSync(rust, ['--translate'], options));
    const nodeSlots = new Map(canonical.nodes.map(({ id }, index) => [String(id), index]));
    const edgeSlots = new Map(canonical.edges.map(({ id }, index) => [String(id), index]));
    for (const seed of [1, 2, 3]) {
      const flags = ['--seed', String(seed)];
      const capture = spawnSync(tracedReference, flags, {
        ...options,
        env: {
          ...process.env,
          TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1',
          TALA_PILOT_TRACE_POST_ROUTING: '1',
        },
      });
      assert.ifError(capture.error);
      assert.equal(capture.status, 0, capture.stderr);
      assert.equal(capture.stdout, execFileSync(reference, flags, options));
      const groupRows = records(capture.stderr, 'TALA_PILOT_CLUSTER_WORKSPACE ').filter(
        ({ index }) => index === 29
      );
      const before = records(capture.stderr, 'TALA_PILOT_POST_ROUTING ').filter(
        ({ stage, index }) => stage === 'BinPack' && index === 32
      );
      const after = records(capture.stderr, 'TALA_PILOT_POST_ROUTING ').filter(
        ({ stage }) => stage === 'PlaceLabels'
      );
      const label = `${fixture.name}, seed ${seed}, labels ${selected.join(',')}`;
      assert(before.length > 0, label);
      assert.equal(after.length, before.length, label);
      assert.equal(groupRows.length, before.length, label);
      for (const [attempt, prior] of before.entries()) {
        const result = after[attempt];
        const { clusters } = groupRows[attempt].workspace;
        assert.equal(clusters.length, 1, label);
        const layout = {
          nodes: prior.nodes.map(({ id, position, width, height }) => ({
            id: graph.nodes[canonical.nodes[nodeSlots.get(id)].inputIndex].id,
            ...position,
            width,
            height,
          })),
          edges: prior.routes.map(({ id, route }) => ({
            id: graph.edges[edgeSlots.get(id)].id,
            points: route,
            label: null,
          })),
        };
        const actual = JSON.parse(
          execFileSync(rust, ['--compound-place-labels'], {
            ...options,
            input: JSON.stringify({
              graph,
              layout,
              clusters: clusters.map(({ members, arrangement, desiredArrangement }) => ({
                members: members.map(({ id }) => nodeSlots.get(id)),
                arrangement,
                desired: desiredArrangement,
              })),
            }),
          })
        );
        const nodeCaptions = new Map(result.nodeLabels.map((caption) => [caption.id, caption]));
        const edgeLabels = new Map(result.edgeLabels.map((caption) => [caption.id, caption]));
        const expected = {
          nodeBoxes: prior.nodes.map(({ id }) => captionBox(nodeCaptions.get(id))),
          edgeBoxes: prior.routes.map(({ id }) => captionBox(edgeLabels.get(id))),
          edgeLabels: prior.routes.map(({ id }) => {
            const caption = edgeLabels.get(id);
            if (!caption) return null;
            const { position: anchor, percentage, width, height } = caption;
            if (anchor.startsWith('UNLOCKED_')) unlocked++;
            return { anchor, percentage, width, height };
          }),
        };
        assert.deepEqual(actual, expected, `${label}, attempt ${attempt + 1}`);
        attempts++;
        edgeCaptions += result.edgeLabels.length;
      }
    }
  }
}
assert(unlocked > 0, 'The fixtures must exercise the cluster-specific percentage search.');
console.log(
  `${attempts} Go label-placement attempts, ${edgeCaptions} edge labels (${unlocked} unlocked).`
);

function records(stderr, prefix) {
  return stderr
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
}

function captionBox(caption) {
  if (!caption) return null;
  const { topLeft, width, height } = caption;
  return { ...topLeft, width, height };
}
