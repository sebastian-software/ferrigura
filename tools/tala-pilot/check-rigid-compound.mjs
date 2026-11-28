import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { measured, orientationFixtures } from './fixtures/selected-orientation.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, rigid-compound Go and Rust binaries.'
);
const prefix = 'TALA_PILOT_RIGID_COMPOUND ';
const fanPrefix = 'TALA_PILOT_HIERARCHY_FAN ';
const rigidWinners = JSON.parse(
  readFileSync(new URL('fixtures/rigid-winners.json', import.meta.url), 'utf8')
);
const compoundFixtures = orientationFixtures.filter(({ members }) => members.length > 0);

for (const fixture of [...rigidWinners, ...compoundFixtures]) {
  const graph = measured(fixture);
  const options = {
    input: JSON.stringify(graph),
    encoding: 'utf8',
    maxBuffer: 8_000_000,
    timeout: 30_000,
  };
  const original = execFileSync(reference, ['--default'], options);
  if (fixture.runtimeSeed) {
    const publicGeometry = geometry(JSON.parse(execFileSync(rust, ['--layout'], options)));
    assert.deepEqual(publicGeometry, geometry(JSON.parse(original)), fixture.name);
    const ordinary = JSON.parse(
      execFileSync(rust, ['--compound-layout'], {
        ...options,
        input: JSON.stringify({ graph, seed: fixture.runtimeSeed }),
      })
    );
    assert.notDeepEqual(ordinary.layout.nodes, publicGeometry.nodes, fixture.name);
  }
  const traced = spawnSync(tracedReference, ['--default'], {
    ...options,
    env: { ...process.env, TALA_PILOT_TRACE_RIGID_COMPOUND: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, original, fixture.name);
  if (fixture.fanEdges) {
    const records = traced.stderr.split('\n').filter((line) => line.startsWith(fanPrefix));
    assert.equal(records.length, 1, fixture.name);
    const changed = JSON.parse(records[0].slice(fanPrefix.length)).map((id) => {
      const match = /\[(\d+)\]$/.exec(id);
      assert(match, id);
      return Number(match[1]);
    });
    assert.deepEqual(
      changed.toSorted((a, b) => a - b),
      fixture.fanEdges,
      fixture.name
    );
  }
  const captures = traced.stderr.split('\n').filter((line) => line.startsWith(prefix));
  assert.equal(captures.length, 2, fixture.name);
  const [placed, translated] = ['placed', 'translated'].map((stage, index) => {
    const marker = prefix + stage + ' ';
    assert(captures[index].startsWith(marker), fixture.name);
    return JSON.parse(captures[index].slice(marker.length));
  });
  const inserted = placed.nodes.map(sourceId);
  const actual = JSON.parse(
    execFileSync(rust, ['--compound-rigid'], {
      ...options,
      input: JSON.stringify({
        graph,
        placed: { nodes: inserted, edges: [] },
      }),
    })
  );
  assert.deepEqual(actual.ids, placed.ids, fixture.name);
  assert.deepEqual(
    actual.roots,
    placed.roots.map((id) => inserted.find((node) => node.id === decode(id))),
    fixture.name
  );
  assert.deepEqual(actual.interfaces, placed.interfaces, fixture.name);
  assert.deepEqual(actual.dag, placed.dag, fixture.name);
  assert.deepEqual(
    actual.levels,
    placed.ranks.map(({ level }) => level),
    fixture.name
  );
  const objective = placed.dag.reduce(
    (cost, { owners: [from, to], weight }) =>
      cost + weight * (placed.ranks[to].level - placed.ranks[from].level),
    0
  );
  assert.equal(actual.rankObjective, objective, fixture.name);
  assert.deepEqual(actual.positionedRanks, placed.ranks, fixture.name);
  const after = byId(translated.nodes.map(sourceId));
  assert.deepEqual(byId(actual.placement.nodes), after, fixture.name);
  const expectedBlocks = translated.roots.map((id) => after[decode(id)]);
  assert.deepEqual(actual.placement.blocks, expectedBlocks, fixture.name);
}
console.log(
  `Matched rigid proxy topology, DAG, ranks and translated coordinates for ${rigidWinners.length + compoundFixtures.length} pinned Go proposals.`
);

function byId(nodes) {
  return Object.fromEntries(nodes.map((node) => [node.id, node]));
}

function sourceId(node) {
  return { ...node, id: decode(node.id) };
}

function decode(debug) {
  const encoded = debug.split('.').at(-1);
  assert.match(encoded, /^n(?:[0-9a-f]{2})+$/);
  return Buffer.from(encoded.slice(1), 'hex').toString('utf8');
}

function geometry({ nodes, edges }) {
  return {
    nodes,
    edges: edges.map(({ id, points, label }) => ({ id, points, label: label ?? null })),
  };
}
