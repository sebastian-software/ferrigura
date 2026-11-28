// Rebuild the first selected routes of disconnected rectangular compounds.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, traced, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && traced && rust, 'Pass the Go, cluster-workspace Go and Rust executables.');

const prefix = 'TALA_PILOT_POST_ROUTING ';
let attempts = 0;
let pathCount = 0;
for (const name of ['detached-cycles', 'detached-labeled-cycles']) {
  const input = await readFile(
    new URL(`fixtures/disconnected-compounds/${name}.measured.json`, import.meta.url),
    'utf8'
  );
  const options = { input, encoding: 'utf8', timeout: 30_000, maxBuffer: 8_000_000 };
  const graph = JSON.parse(input);
  const translated = JSON.parse(execFileSync(rust, ['--translate'], options));
  const nodeIds = new Map(
    translated.nodes.map(({ id, inputIndex }) => [String(id), graph.nodes[inputIndex].id])
  );
  const edgeIds = new Map(
    translated.edges.map(({ id }, index) => [String(id), graph.edges[index].id])
  );
  const order = JSON.parse(execFileSync(rust, ['--compound-routing-order'], options));
  assert.equal(order.subgraphs.filter(({ edges }) => edges.length > 0).length, 2, name);

  for (const seed of [1, 2, 3]) {
    const label = `${name} seed ${seed}`;
    const flags = ['--seed', String(seed)];
    const observed = spawnSync(traced, flags, {
      ...options,
      env: { ...process.env, TALA_PILOT_TRACE_POST_ROUTING: '1' },
    });
    assert.ifError(observed.error);
    assert.equal(observed.status, 0, observed.stderr);
    assert.equal(observed.stdout, execFileSync(reference, flags, options), label);
    const captures = observed.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
    const initial = captures.find(({ index }) => index === 21);
    assert(initial, label);
    const nodes = initial.nodes.map(({ id, position, width, height }) => ({
      id: nodeIds.get(id),
      ...position,
      width,
      height,
    }));
    const native = JSON.parse(
      execFileSync(rust, ['--compound-route-positioned'], {
        ...options,
        input: JSON.stringify({ graph, nodes, clusters: [] }),
      })
    );
    const expected = new Map(initial.routes.map(({ id, route }) => [edgeIds.get(id), route]));
    assert.deepEqual(new Map(native.map(({ id, points }) => [id, points])), expected, label);
    attempts++;
    pathCount += expected.size;
  }
}
console.log(
  `Matched ${pathCount} positioned routes on ${attempts} disconnected compound attempts.`
);
