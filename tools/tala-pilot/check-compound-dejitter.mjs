// Compare native compound node adjustments and the reroute decision with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, placement-bodies Go and Rust binaries.'
);
const prefix = 'TALA_PILOT_PLACEMENT_BODIES ';
let bodies = 0;
let paths = 0;
let rerouted = 0;

// The current captures no longer move a node in Dejitter. The recorded Service
// Mesh input keeps a seed that moves nodes and one that leaves them in place.
const fixtures = [
  { fixture: 'library-architecture', path: 'captures/library-architecture.measured.json' },
  { fixture: 'service-mesh', path: 'captures/service-mesh.measured.json' },
  {
    fixture: 'recorded service-mesh',
    path: 'recorded-inputs/service-mesh.measured.json',
    moves: (seed) => seed !== 2,
  },
];
for (const { fixture, path, moves } of fixtures) {
  const input = await readFile(new URL(path, import.meta.url), 'utf8');
  const options = { input, encoding: 'utf8', maxBuffer: 8_000_000, timeout: 30_000 };
  const graph = JSON.parse(input);
  for (const seed of [1, 2, 3]) {
    const label = `${fixture} seed ${seed}`;
    const flags = ['--seed', String(seed)];
    const traced = spawnSync(tracedReference, flags, {
      ...options,
      env: {
        ...process.env,
        TALA_PILOT_TRACE_PLACEMENT_BODIES: '1',
        TALA_PILOT_TRACE_COMPOUND_BODIES: '1',
        TALA_PILOT_TRACE_DEJITTER_ROUTES: '1',
      },
    });
    assert.ifError(traced.error);
    assert.equal(traced.status, 0, traced.stderr);
    assert.equal(traced.stdout, execFileSync(reference, flags, options), label);
    const records = traced.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
    const record = (index) => {
      const selected = records.filter((entry) => entry.index === index && entry.seed === seed);
      assert.equal(selected.length, 1, `${label} trace stage ${index}`);
      return selected[0];
    };
    const rawPaths = (stage) => {
      const routes = stage.routes.toSorted((left, right) => left.index - right.index);
      assert.equal(routes.length, graph.edges.length);
      return routes.map(({ index, points }, ordinal) => {
        assert.equal(index, ordinal);
        return points;
      });
    };
    const native = (command, data) =>
      JSON.parse(
        execFileSync(rust, [command], {
          ...options,
          input: JSON.stringify(data),
        })
      );
    const positioned = native('--compound-routing-bodies', { graph, seed });
    const byId = (nodes) => Object.fromEntries(nodes.map((node) => [node.id, node]));
    assert.deepEqual(byId(positioned), byId(record(22).nodes), `${label} pre-Dejitter geometry`);
    const adjusted = native('--compound-dejitter', {
      graph,
      nodes: positioned,
      paths: rawPaths(record(22)),
    });
    const go = record(23);
    assert.equal(adjusted.changed, go.forceReroute, `${label} reroute decision`);
    assert.deepEqual(byId(adjusted.nodes), byId(go.nodes), `${label} Dejitter geometry`);
    assert.deepEqual(adjusted.paths, rawPaths(go), `${label} Dejitter paths`);
    assert.deepEqual(byId(adjusted.nodes), byId(record(24).nodes), `${label} rerouting geometry`);
    if (!adjusted.changed) {
      assert.deepEqual(adjusted.paths, rawPaths(record(24)), `${label} unchanged paths`);
    }
    if (moves) {
      assert.equal(adjusted.changed, moves(seed), `${label} moving and stationary witnesses`);
    }
    bodies += adjusted.nodes.length;
    paths += adjusted.paths.length;
    rerouted += Number(adjusted.changed);
  }
}

console.log(
  `Matched ${bodies} compound bodies, ${paths} adjusted raw routes and ${rerouted} reroute decisions against pinned Go.`
);
