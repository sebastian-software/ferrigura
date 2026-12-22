// Compare native tree OVG geometry and installed tree routes with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    trace: { type: 'string' },
    cluster: { type: 'string' },
    rust: { type: 'string' },
  },
});
assert(values.reference && values.trace && values.cluster && values.rust);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
const input = await readFile(
  new URL('captures/publishing-flow.measured.json', import.meta.url),
  'utf8'
);
const expectedOutput = execFileSync(resolve(values.reference), ['--default'], {
  ...options,
  input,
});
const cluster = spawnSync(resolve(values.cluster), ['--default'], {
  ...options,
  input,
  env: { ...process.env, TALA_PILOT_TRACE_CLUSTER_WORKSPACE: '1' },
});
assert.ifError(cluster.error);
assert.equal(cluster.status, 0, cluster.stderr);
assert.equal(cluster.stdout, expectedOutput, 'The cluster overlay changed the default output.');
const firstRoutes = records(cluster.stderr.split('\n'), 'CLUSTER_WORKSPACE').filter(
  ({ index }) => index === 21
);
assert.equal(firstRoutes.length, 3);
for (const seed of [1, 2, 3]) {
  const args = ['--seed', String(seed)];
  const traced = spawnSync(resolve(values.trace), args, {
    ...options,
    input,
    env: { ...process.env, TALA_PILOT_TRACE_TREE_ROUTING: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(
    traced.stdout,
    execFileSync(resolve(values.reference), args, { ...options, input }),
    `Seed ${seed}: tree overlay changed the output`
  );
  const lines = traced.stderr.split('\n');
  // Go routes the trees twice in each seed: the first EdgeRouting and a later
  // pass on moved bodies. The native probe replays the first pass; the
  // end-to-end check compares the final routes.
  const allPlans = records(lines, 'TREE_PATH');
  const allFixed = records(lines, 'FIXED_TREE_ROUTE');
  assert.equal(allPlans.length, 6, `Seed ${seed}: two passes of 3 tree plans`);
  assert.equal(allFixed.length, 4, `Seed ${seed}: two passes of 2 fixed tree routes`);
  const plans = allPlans.slice(0, 3);
  const fixed = allFixed.slice(0, 2);
  const request = JSON.stringify({ graph: JSON.parse(input), seed });
  const run = (program) =>
    JSON.parse(execFileSync(resolve(values.rust), [program], { ...options, input: request }));
  const { routingReady } = run('--ordinary-placement');
  const { planned, fixedRoutes, selectedRoutes } = run('--ordinary-tree-routing');
  const identify = ({ edge, ...route }) => ({ edge: routingReady.edges[edge].id, ...route });
  assert.deepEqual(planned.map(identify), plans, `Seed ${seed}: ordered tree visibility`);
  assert.deepEqual(fixedRoutes.map(identify), fixed, `Seed ${seed}: fixed tree routes`);
  const expected = firstRoutes.find((record) => record.seed === seed);
  assert(expected);
  assert.deepEqual(
    selectedRoutes.toSorted((a, b) => a.edge - b.edge),
    expected.workspace.edges.map(({ route: points }, edge) => ({ edge, points })),
    `Seed ${seed}: all first EdgeRouting polylines`
  );
  console.log(`Seed ${seed} matched 3 tree plans, 2 fixed OVG walks and all 9 selected routes.`);
}

function records(lines, kind) {
  const prefix = `TALA_PILOT_${kind} `;
  return lines.flatMap((line) =>
    line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []
  );
}
