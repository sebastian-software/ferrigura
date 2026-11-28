// Match restored compound graph inventories and the routing split against pinned Go.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

import { disconnectedCompounds, mixedCompound } from './fixtures/compound-packing.mjs';
import { measured } from './fixtures/selected-orientation.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, placement-bodies Go and Rust binaries.'
);
const prefix = 'TALA_PILOT_PLACEMENT_BODIES ';
let partitions = 0;
let incidentEdges = 0;
let reordered = 0;
let disconnected = 0;

const fixtures = await Promise.all(
  ['library-architecture', 'service-mesh', 'native-boundary'].map(async (name) => [
    name,
    await readFile(new URL(`captures/${name}.measured.json`, import.meta.url), 'utf8'),
  ])
);
fixtures.push(
  ['disconnected compounds', JSON.stringify(disconnectedCompounds())],
  ['cross-container anchored component', JSON.stringify(mixedCompound())]
);
const grouped = JSON.parse(
  await readFile(new URL('fixtures/compound-clusters.json', import.meta.url), 'utf8')
);
for (const fixture of grouped) {
  const input = JSON.stringify(measured(fixture));
  const { clusters } = JSON.parse(execFileSync(rust, ['--leaf-clusters'], { input }));
  assert.equal(clusters.length, 1, fixture.name);
  assert.equal(clusters[0].container, null, fixture.name);
  fixtures.push([fixture.name, input]);
}

// These measured Mermaid inputs cover a nested cluster next to an inner frame
// and a nested scope whose enclosing frame participates in a root-level cycle.
for (const fixture of ['with-inner-frame', 'with-outer-cycle']) {
  const input = await readFile(
    new URL(`fixtures/nested-clusters/${fixture}.measured.json`, import.meta.url),
    'utf8'
  );
  const translated = JSON.parse(execFileSync(rust, ['--translate'], { input }));
  const campusIndex = JSON.parse(input).nodes.findIndex(({ id }) => id === 'Campus');
  const campus = translated.nodes.find(({ inputIndex }) => inputIndex === campusIndex);
  const { clusters } = JSON.parse(execFileSync(rust, ['--leaf-clusters'], { input }));
  assert(campus, fixture);
  assert.equal(clusters.length, 1, fixture);
  assert.equal(clusters[0].container, campus.id, fixture);
  assert.equal(clusters[0].nodes.length, 2, fixture);
  fixtures.push([fixture, input]);
}

const twoScopes = await readFile(
  new URL('fixtures/nested-clusters/with-two-nested-clusters.measured.json', import.meta.url),
  'utf8'
);
const { clusters: twoGroups } = JSON.parse(
  execFileSync(rust, ['--leaf-clusters'], { input: twoScopes })
);
assert.equal(twoGroups.length, 2);
assert(twoGroups.every(({ container }) => container !== null));
assert.notEqual(twoGroups[0].container, twoGroups[1].container);
fixtures.push(['two nested scopes', twoScopes, true]);

const seededOrders = new Set();
for (const [fixture, input, seeded] of fixtures) {
  const options = { input, encoding: 'utf8', maxBuffer: 8_000_000, timeout: 30_000 };
  const translated = JSON.parse(execFileSync(rust, ['--translate'], options));
  const stable = seeded
    ? null
    : JSON.parse(execFileSync(rust, ['--compound-routing-order'], options));
  const graph = JSON.parse(input);
  for (const seed of [1, 2, 3]) {
    const order =
      stable ??
      JSON.parse(
        execFileSync(rust, ['--grouped-compound-routing-order'], {
          ...options,
          input: JSON.stringify({ graph, seed }),
        })
      );
    if (seeded) seededOrders.add(order.nodes.join(','));
    const expected = inventory(order, translated);
    if (order.edges.some((index, i) => i !== index)) reordered++;
    if (order.subgraphs.length > 1 && order.subgraphs.some(({ edges }) => edges.length === 0)) {
      disconnected++;
    }
    const label = `${fixture} seed ${seed}`;
    const flags = ['--seed', String(seed)];
    const traced = spawnSync(tracedReference, flags, {
      ...options,
      env: {
        ...process.env,
        TALA_PILOT_TRACE_PLACEMENT_BODIES: '1',
        TALA_PILOT_TRACE_COMPOUND_BODIES: '1',
        TALA_PILOT_TRACE_COMPOUND_ROUTING_ORDER: '1',
      },
    });
    assert.ifError(traced.error);
    assert.equal(traced.status, 0, traced.stderr);
    assert.equal(traced.stdout, execFileSync(reference, flags, options), label);
    const stages = traced.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)))
      .filter(({ routingOrder }) => routingOrder);
    assert(stages.length >= 2 && stages.length % 2 === 0, `${label}: incomplete routing pairs`);
    assert.deepEqual(
      stages.map(({ index }) => index),
      Array.from({ length: stages.length }, (_, i) => (i % 2 === 0 ? 20 : 21)),
      label
    );
    for (const { index, routingOrder } of stages) {
      assert.deepEqual(expected, routingOrder, `${label} stage ${index} topology`);
      partitions += order.subgraphs.length;
      incidentEdges += order.incident.flat().length;
    }
  }
}

assert.equal(seededOrders.size, 2, 'Two vessel orders must be exercised by the requested seeds.');
assert(reordered > 0, 'At least one fixture must reorder authored edges.');
assert(disconnected > 0, 'The split must retain an edgeless component between routed ones.');
console.log(
  `Matched ${partitions} compound routing partitions and ${incidentEdges} ordered incidences against pinned Go.`
);

function inventory(order, translated) {
  const nodes = (indices) => indices.map((index) => translated.nodes[index].id);
  const edges = (indices) => indices.map((index) => translated.edges[index].id);
  return {
    nodes: order.nodes.map((index) => ({
      id: translated.nodes[index].id,
      parent: order.parents[index] === null ? null : translated.nodes[order.parents[index]].id,
      children: nodes(order.children[index + 1]),
      incident: edges(order.incident[index]),
    })),
    edges: edges(order.edges),
    roots: nodes(order.children[0]),
    containers: nodes(order.containers),
    subgraphs: order.subgraphs.map((scope) => ({
      nodes: nodes(scope.nodes),
      edges: edges(scope.edges),
    })),
  };
}
