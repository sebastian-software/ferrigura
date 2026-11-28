// Rebuild the first selected routes of disconnected rectangular compounds.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, traced, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && traced && rust, 'Pass the Go, cluster-workspace Go and Rust executables.');

const workspacePrefix = 'TALA_PILOT_CLUSTER_WORKSPACE ';
const prefix = 'TALA_PILOT_POST_ROUTING ';
let attempts = 0;
let pathCount = 0;
for (const [name, scopes, groups] of [
  ['detached-cycles', 2, 0],
  ['detached-labeled-cycles', 2, 0],
  ['detached-leaf-and-ordinary', 2, 1],
  ['detached-leaf-groups', 3, 3],
  ['detached-shape-ports', 2, 0],
  ['detached-shaped-captions', 2, 0],
  ['detached-circular-leaves', 2, 1],
  ['detached-shaped-neighbor', 1, 1],
]) {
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
  const nodeSlots = new Map(translated.nodes.map(({ id }, index) => [String(id), index]));
  for (const seed of [1, 2, 3]) {
    const label = `${name} seed ${seed}`;
    const flags = ['--seed', String(seed)];
    const order = JSON.parse(
      groups
        ? execFileSync(rust, ['--grouped-compound-routing-order'], {
            ...options,
            input: JSON.stringify({ graph, seed }),
          })
        : execFileSync(rust, ['--compound-routing-order'], options)
    );
    assert(order.subgraphs.length > 1, label);
    assert.equal(order.subgraphs.filter(({ edges }) => edges.length > 0).length, scopes, label);
    const observed = spawnSync(traced, flags, {
      ...options,
      env: {
        ...process.env,
        TALA_PILOT_TRACE_POST_ROUTING: '1',
        TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1',
      },
    });
    assert.ifError(observed.error);
    assert.equal(observed.status, 0, observed.stderr);
    assert.equal(observed.stdout, execFileSync(reference, flags, options), label);
    const lines = observed.stderr.split('\n');
    const initial = entries(lines, prefix).find(({ index }) => index === 21);
    assert(initial, label);
    const nodes = initial.nodes.map(({ id, position, width, height }) => ({
      id: nodeIds.get(id),
      ...position,
      width,
      height,
    }));
    const workspace = entries(lines, workspacePrefix).find(({ index }) => index === 21)?.workspace;
    const clusters = (workspace?.clusters ?? []).map(
      ({ members, arrangement, desiredArrangement }) => ({
        members: members.map(({ id }) => nodeSlots.get(id)),
        arrangement,
        desired: desiredArrangement,
      })
    );
    assert.equal(clusters.length, groups, label);
    const native = JSON.parse(
      execFileSync(rust, ['--compound-route-positioned'], {
        ...options,
        input: JSON.stringify({ graph, nodes, clusters, seed }),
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

function entries(lines, prefix) {
  return lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
}
