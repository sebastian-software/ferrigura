// Compare the route tail and its score from positioned nested rectangles.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, traced, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && traced && rust, 'Pass the Go, traced Go, and native Rust executables.');
const stagePrefix = 'TALA_PILOT_PLACEMENT_BODIES ';
const scorePrefix = 'tala-candidate ';
let checked = 0;
let edges = 0;
for (const fixture of ['library-architecture', 'native-boundary', 'service-mesh']) {
  const input = await readFile(
    new URL(`captures/${fixture}.measured.json`, import.meta.url),
    'utf8'
  );
  const graph = JSON.parse(input);
  const options = { input, encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
  const capture = spawnSync(traced, ['--default'], {
    ...options,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_PLACEMENT_BODIES: '1',
      TALA_PILOT_TRACE_COMPOUND_BODIES: '1',
      TALA_PILOT_TRACE_DEJITTER_ROUTES: '1',
      TALA_TRACE_CANDIDATE_SCORE: '1',
    },
  });
  assert.ifError(capture.error);
  assert.equal(capture.status, 0, capture.stderr);
  assert.equal(capture.stdout, execFileSync(reference, ['--default'], options), fixture);
  const records = (prefix) =>
    capture.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
  const scores = records(scorePrefix);
  const stages = records(stagePrefix);
  assert.deepEqual(scores.map(({ seed }) => seed).sort(), [1, 2, 3], fixture);
  for (const { seed, penalty, area, work } of scores) {
    const context = `${fixture} seed ${seed}`;
    const tail = stages.filter((entry) => entry.index === 24 && entry.seed === seed);
    assert.equal(tail.length, 1, context);
    const [positioned] = tail;
    const layout = {
      nodes: positioned.nodes,
      edges: positioned.routes.map(({ index, points }) => ({ id: graph.edges[index].id, points })),
    };
    const actual = JSON.parse(
      execFileSync(rust, ['--compound-finish-positioned'], {
        ...options,
        input: JSON.stringify({ graph, layout }),
      })
    );
    const expected = JSON.parse(execFileSync(reference, ['--seed', String(seed)], options));
    assert.deepEqual(geometry(actual.layout), geometry(expected), `${context} geometry`);
    assert.deepEqual(actual.evaluation, { score: { penalty, area }, work }, `${context} score`);
    checked++;
    edges += actual.layout.edges.length;
  }
}
console.log(
  `Matched final routed geometry, scoring, and work on ${checked} compound seed results (${edges} edges).`
);

function geometry({ nodes, edges }) {
  return {
    nodes: nodes.toSorted((left, right) => left.id.localeCompare(right.id)),
    edges: edges
      .map(({ id, points, label }) => ({ id, points, label: label ?? null }))
      .sort((left, right) => left.id.localeCompare(right.id)),
  };
}
