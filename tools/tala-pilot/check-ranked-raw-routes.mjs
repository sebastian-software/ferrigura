import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { measured, orientationFixtures } from './fixtures/selected-orientation.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, raw-routing Go and Rust binaries.'
);
const prefix = 'TALA_PILOT_RAW_ROUTES ';
const selectedPrefix = 'TALA_PILOT_SELECTED_ROUTES ';
const rigidWinners = JSON.parse(
  readFileSync(new URL('fixtures/rigid-winners.json', import.meta.url), 'utf8')
).slice(0, 2);
const compounds = orientationFixtures.filter(
  ({ members, trial }) => members.length && trial === 'distinct'
);
const fixtures = [...rigidWinners, ...compounds].map((fixture) => ({
  name: fixture.name,
  input: JSON.stringify(measured(fixture)),
  flags: ['--default'],
  clusters: 0,
}));
for (const [name, seeds, clusters] of [
  ['with-ranked-outer-reroute', [1, 2, 3], 1],
  ['with-rigid-two-nested-clusters', [2, 3], 2],
]) {
  const input = readFileSync(
    new URL(`fixtures/nested-clusters/${name}.measured.json`, import.meta.url),
    'utf8'
  );
  for (const seed of seeds) {
    fixtures.push({
      name: `${name} seed ${seed}`,
      input,
      flags: ['--seed', String(seed)],
      clusters,
    });
  }
}
let paths = 0;

for (const fixture of fixtures) {
  const options = {
    input: fixture.input,
    encoding: 'utf8',
    maxBuffer: 16_000_000,
    timeout: 30_000,
  };
  const original = execFileSync(reference, fixture.flags, options);
  const traced = spawnSync(tracedReference, fixture.flags, {
    ...options,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_RAW_ROUTES: '1',
      TALA_PILOT_TRACE_RANKED_RAW_ROUTES: '1',
      TALA_PILOT_TRACE_GROUPED_RAW_ROUTES: fixture.clusters ? '1' : '0',
    },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, original, fixture.name);
  const lines = traced.stderr.split('\n');
  const ranked = lines.flatMap((line, index) => {
    if (!line.startsWith(prefix)) return [];
    const capture = JSON.parse(line.slice(prefix.length));
    return capture.input.ranks ? [{ capture, index }] : [];
  });
  assert.equal(ranked.length, 1, fixture.name);
  const {
    capture: { input, flavor, cost, routes },
    index,
  } = ranked[0];
  assert.equal(input.clusters?.length ?? 0, fixture.clusters, fixture.name);
  assert.equal(flavor, 'TopDownLeftRight', fixture.name);
  const native = JSON.parse(
    execFileSync(rust, ['--raw-route-flavors'], { ...options, input: JSON.stringify(input) })
  );
  assert.equal(native.flavors.length, 1, fixture.name);
  assert.equal(native.flavors[0].flavor, flavor, fixture.name);
  assert(Math.abs(native.flavors[0].cost - cost) < 1e-8, fixture.name);
  assert.deepEqual(native.flavors[0].routes.map(geometry), routes.map(geometry), fixture.name);
  for (const [index, route] of routes.entries()) {
    assert(Math.abs(native.flavors[0].routes[index].cost - route.cost) < 1e-8, fixture.name);
  }
  const selected = lines.slice(index + 1).find((line) => line.startsWith(selectedPrefix));
  assert(selected, fixture.name);
  assert.deepEqual(
    native.selected,
    JSON.parse(selected.slice(selectedPrefix.length)),
    fixture.name
  );
  paths += routes.length;
}
console.log(
  `Matched ${paths} raw ranked routes and their selected materialization in ${fixtures.length} scopes.`
);

function geometry({ edge, strategy, points }) {
  return { edge, strategy, points };
}
