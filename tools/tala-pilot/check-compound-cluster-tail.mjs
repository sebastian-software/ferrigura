// Replay the route tail of authored compounds after leaf-cluster restoration.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

import { measured } from './fixtures/selected-orientation.mjs';

const [reference, tracedReference, rust, scoreReference] = process.argv
  .slice(2)
  .map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the Go, cluster-workspace Go and native Rust executables.'
);
const fixtures = JSON.parse(
  await readFile(new URL('fixtures/compound-clusters.json', import.meta.url), 'utf8')
).map((fixture) => ({ name: fixture.name, graph: measured(fixture) }));
for (const name of ['with-separated-cluster-lanes', 'with-clustered-straight-candidate']) {
  const input = await readFile(
    new URL(`fixtures/nested-clusters/${name}.measured.json`, import.meta.url),
    'utf8'
  );
  fixtures.push({ name, graph: JSON.parse(input) });
}
const prefix = 'TALA_PILOT_CLUSTER_WORKSPACE ';
let routed = 0;
let rejoined = 0;
let scored = 0;
let adjusted = 0;
let crosshatched = 0;
for (const fixture of fixtures) {
  const { graph } = fixture;
  const options = {
    input: JSON.stringify(graph),
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 64_000_000,
  };
  const canonical = JSON.parse(execFileSync(rust, ['--translate'], options));
  const scores = scoreReference ? scoreCandidates(scoreReference, reference, options) : null;
  const nodes = new Map(canonical.nodes.map(({ id }, index) => [String(id), index]));
  const edgeIds = new Map(
    canonical.edges.map(({ id }, slot) => [String(id), graph.edges[slot].id])
  );
  const project = ({ nodes: bodies, edges }) => ({
    nodes: bodies.map(({ id, position, width, height }) => ({
      id: graph.nodes[canonical.nodes[nodes.get(id)].inputIndex].id,
      ...position,
      width,
      height,
    })),
    edges: edges.map(({ id, route }) => ({ id: edgeIds.get(id), points: route, label: null })),
  });
  const authoredOrder = (workspace) => {
    const layout = project(workspace);
    const bodies = new Map(layout.nodes.map((node) => [node.id, node]));
    const routes = new Map(layout.edges.map((edge) => [edge.id, edge.points]));
    return {
      nodes: canonical.nodes.map(({ inputIndex }) => bodies.get(graph.nodes[inputIndex].id)),
      paths: graph.edges.map(({ id }) => routes.get(id)),
    };
  };
  for (const seed of [1, 2, 3]) {
    const flags = ['--seed', String(seed)];
    const capture = spawnSync(tracedReference, flags, {
      ...options,
      env: {
        ...process.env,
        TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1',
        TALA_PILOT_TRACE_COMPOUND_CLUSTER_TAIL: '1',
      },
    });
    assert.ifError(capture.error);
    assert.equal(capture.status, 0, capture.stderr);
    assert.equal(capture.stdout, execFileSync(reference, flags, options));
    const runs = [];
    for (const line of capture.stderr.split('\n').filter((line) => line.startsWith(prefix))) {
      const row = JSON.parse(line.slice(prefix.length));
      if (row.index === 3) runs.push(new Map());
      runs.at(-1).set(row.index, row.workspace);
    }
    assert(runs.length > 0, fixture.name);
    for (const [index, run] of runs.entries()) {
      const label = `${fixture.name}, seed ${seed}, attempt ${index + 1}`;
      const { clusters } = run.get(24);
      assert.equal(clusters.length, 1, label);
      const groups = clusters.map(({ members, arrangement, desiredArrangement }) => ({
        members: members.map(({ id }) => nodes.get(id)),
        arrangement,
        desired: desiredArrangement,
      }));
      const firstRoutes = authoredOrder(run.get(21));
      const beforeAdjustment = authoredOrder(run.get(22));
      const diagonals = JSON.parse(
        execFileSync(rust, ['--compound-crosshatch'], {
          ...options,
          input: JSON.stringify({ graph, ...firstRoutes, clusters: groups }),
        })
      );
      assert.deepEqual(diagonals, beforeAdjustment.paths, `${label}: Crosshatch`);
      crosshatched += firstRoutes.paths.filter(
        (path, index) => JSON.stringify(path) !== JSON.stringify(diagonals[index])
      ).length;
      const afterAdjustment = authoredOrder(run.get(23));
      const clustered = new Set(clusters.flatMap(({ members }) => members.map(({ id }) => id)));
      const movement = JSON.parse(
        execFileSync(rust, ['--compound-dejitter'], {
          ...options,
          input: JSON.stringify({
            graph,
            ...beforeAdjustment,
            clusterNodes: canonical.nodes.map(({ id }) => clustered.has(String(id))),
          }),
        })
      );
      assert.deepEqual(
        movement,
        {
          ...afterAdjustment,
          changed: JSON.stringify(beforeAdjustment.nodes) !== JSON.stringify(afterAdjustment.nodes),
        },
        `${label}: Dejitter`
      );
      adjusted++;
      const positioned = project(run.get(24));
      const { layout, evaluation } = JSON.parse(
        execFileSync(rust, ['--compound-finish-positioned'], {
          ...options,
          input: JSON.stringify({
            graph,
            layout: positioned,
            clusters: groups,
          }),
        })
      );
      assert.deepEqual(layout, project(run.get(36)), label);
      if (scores && index === 0) {
        assert.deepEqual(evaluation, scores.get(seed), label);
        scored++;
      }
      const before = project(run.get(28)).edges;
      const after = project(run.get(29)).edges;
      rejoined += before.filter(
        ({ points }, edge) => JSON.stringify(points) !== JSON.stringify(after[edge].points)
      ).length;
      routed += layout.edges.length;
    }
  }
}
assert(rejoined >= 2, 'The fixtures must exercise branch rejoining.');
assert(crosshatched > 0, 'The fixtures must share cluster ports.');
console.log(`Matched ${routed} finished clustered compound routes (${rejoined} rejoined by Go).`);
console.log(`Matched ${crosshatched} Crosshatch route conversions.`);
console.log(`Matched cluster-aware Dejitter on ${adjusted} routing attempts.`);
if (scoreReference)
  console.log(`Matched scores and work for ${scored} grouped compound seed attempts.`);

function scoreCandidates(scoring, baseline, options) {
  const capture = spawnSync(scoring, ['--default'], {
    ...options,
    env: { ...process.env, TALA_TRACE_CANDIDATE_SCORE: '1' },
  });
  assert.ifError(capture.error);
  assert.equal(capture.status, 0, capture.stderr);
  assert.equal(capture.stdout, execFileSync(baseline, ['--default'], options));
  const prefix = 'tala-candidate ';
  const records = capture.stderr.split('\n').filter((line) => line.startsWith(prefix));
  assert.equal(records.length, 3);
  return new Map(
    records.map((line) => {
      const { seed, penalty, area, work } = JSON.parse(line.slice(prefix.length));
      return [seed, { score: { penalty, area }, work }];
    })
  );
}
