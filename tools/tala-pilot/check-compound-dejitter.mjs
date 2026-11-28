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

for (const fixture of ['library-architecture', 'service-mesh']) {
  const input = await readFile(
    new URL(`captures/${fixture}.measured.json`, import.meta.url),
    'utf8'
  );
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
    if (fixture === 'service-mesh') {
      assert.equal(adjusted.changed, seed !== 2, `${label} moving and stationary witnesses`);
    }
    bodies += adjusted.nodes.length;
    paths += adjusted.paths.length;
    rerouted += Number(adjusted.changed);
  }
}

console.log(
  `Matched ${bodies} compound bodies, ${paths} adjusted raw routes and ${rerouted} reroute decisions against pinned Go.`
);
