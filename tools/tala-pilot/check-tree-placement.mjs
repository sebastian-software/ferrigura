// Compare the measured tree-placement kernel before outer direction and packing.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    trace: { type: 'string' },
    rust: { type: 'string' },
    write: { type: 'boolean' },
  },
});
assert(values.reference && values.trace && values.rust, 'Pass --reference, --trace and --rust.');

const options = { encoding: 'utf8', maxBuffer: 16_000_000, timeout: 60_000 };
const input = await readFile(
  new URL('captures/publishing-flow.measured.json', import.meta.url),
  'utf8'
);
const graph = JSON.parse(input);
const oracle = execFileSync(resolve(values.reference), ['--default'], { ...options, input });
const traced = spawnSync(resolve(values.trace), ['--default'], {
  ...options,
  input,
  env: { ...process.env, TALA_PILOT_TRACE_TREE_PLACEMENT: '1' },
});
assert.ifError(traced.error);
assert.equal(traced.status, 0, traced.stderr);
assert.equal(traced.stdout, oracle, 'Tracing changed the pinned default Go output.');
const trace = (kind) => {
  const prefix = `TALA_PILOT_TREE_${kind} `;
  return traced.stderr
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
};
const boundaries = trace('PLACEMENT');
const trials = trace('TILE');
assert.equal(boundaries.length, 6);
assert.equal(trials.length, 12);

const snapshots = [];
for (const seed of [1, 2, 3]) {
  const run = (mode, input) =>
    JSON.parse(
      execFileSync(resolve(values.rust), [mode], {
        ...options,
        input: JSON.stringify(input),
      })
    );
  const {
    clusters: [cluster],
  } = run('--cluster-workspace', { graph, seed });
  const inSeed = (record) => record.nodes.some(({ id }) => id === cluster.vessel.id);
  const stages = boundaries.filter(inSeed);
  assert.equal(stages.length, 2, `Seed ${seed}: incomplete placement trace`);
  const before = stages.find(({ stage }) => stage === 'before');
  const after = stages.find(({ stage }) => stage === 'after');
  assert(before && after && before.direction === 'Right');
  assert.equal(before.nodes.length, 5);
  assert.equal(after.nodes.length, 8);
  assert.equal(after.edges.length, 9);
  const attached = after.forest.flatMap(({ branches }) => branches.flatMap(owningOrder));
  const members = new Set(attached.map(({ id }) => id));
  assert.equal(members.size, 3);
  const placedTrials = trials
    .filter(inSeed)
    .map(({ sentinel, orientation, distance, ratio, nodes }) => ({
      sentinel,
      orientation,
      distance,
      ratio,
      positions: nodes
        .filter(({ id }) => members.has(id))
        .map(({ id, position }) => [id, position])
        .sort(([a], [b]) => (a < b ? -1 : Number(a > b))),
    }));
  assert.deepEqual(
    placedTrials.map(({ orientation }) => orientation),
    ['Bottom', 'Top', 'Left', 'Right']
  );
  const expected = {
    nodes: after.nodes,
    edges: after.edges,
    children: after.children,
    trials: placedTrials,
    attachments: attached.map(({ id, orientation, edge }) => ({
      id,
      orientation,
      edge: edge.id,
      hint: edge.hint,
      percentage: edge.percentage,
    })),
  };
  const actual = run('--tree-placement', { graph, seed, core: before });
  assert.deepEqual(actual, expected, `Seed ${seed}: native ordinary tree placement`);
  snapshots.push({ seed, core: before, expected });
  console.log(`Seed ${seed} matched 4 tree trials and both forms of ordered member restoration.`);
}

const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/ordinary_trees/publishing.json',
  import.meta.url
);
if (values.write) {
  await writeFile(fixture, `${JSON.stringify(snapshots[0], null, 2)}\n`);
} else {
  assert.deepEqual(snapshots[0], JSON.parse(await readFile(fixture, 'utf8')));
}

function owningOrder(root) {
  const queue = [root];
  for (let index = 0; index < queue.length; index += 1) queue.push(...queue[index].children);
  return [...queue.slice(1), root];
}
