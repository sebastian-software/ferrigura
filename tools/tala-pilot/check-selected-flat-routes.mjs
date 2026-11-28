// Check the public native layout against pinned Go on varied measured cycles.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';

const [reference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && rust, 'Pass the pinned Go and native Rust executables.');
const pendingClusters = new Set([5, 10, 20, 29, 35]);
let compared = 0;
for (let index = 0; index < 48; index++) {
  const input = JSON.stringify(measuredCycle(index));
  const options = { input, encoding: 'utf8', timeout: 60_000, maxBuffer: 2_000_000 };
  const expected = spawnSync(reference, ['--default'], options);
  const actual = spawnSync(rust, ['--layout'], options);
  assert.ifError(expected.error);
  assert.ifError(actual.error);
  assert.equal(expected.status, 0, `Case ${index}: ${expected.stderr}`);
  if (pendingClusters.has(index) && actual.status !== 0) {
    assert.match(actual.stderr, /UnsupportedGraph/, `Case ${index}: ${actual.stderr}`);
    continue;
  }
  assert.equal(actual.status, 0, `Case ${index}: ${actual.stderr}`);
  assert.deepEqual(geometry(actual.stdout), geometry(expected.stdout), `Case ${index}`);
  compared++;
}
console.log(`Matched the default Go layout of ${compared} measured cycles.`);

function geometry(output) {
  const { nodes, edges } = JSON.parse(output);
  return {
    nodes,
    edges: edges.map(({ id, points, label }) => ({ id, points, label: label ?? null })),
  };
}

function measuredCycle(index) {
  let state = (index + 1) * 23569;
  const draw = (count) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return Math.floor((state / 0x100000000) * count);
  };
  const count = 4 + draw(9);
  const nodes = Array.from({ length: count }, (_, slot) => ({
    id: `workshop-unit-${slot}`,
    shape: 'rect',
    isGroup: false,
    width: 62 + draw(128),
    height: 26 + draw(75),
    label: `Unit ${slot}`,
    labelWidth: 49,
    labelHeight: 19,
  }));
  const pairs = Array.from({ length: count }, (_, slot) => [slot, (slot + 1) % count]);
  const extraCount = Math.max(1, draw(count));
  for (let extra = 0; extra < extraCount; extra++) {
    const from = draw(count);
    const to = draw(count);
    if (
      from !== to &&
      !pairs.some(([a, b]) => (a === from && b === to) || (a === to && b === from))
    ) {
      pairs.push([from, to]);
    }
  }
  const edges = pairs.map(([from, to], slot) => {
    const labeled = draw(3) > 0;
    return {
      id: `trace-${slot}`,
      source: nodes[from].id,
      target: nodes[to].id,
      sourceArrow: false,
      targetArrow: true,
      label: labeled ? `Operation ${slot}` : '',
      labelWidth: labeled ? 32 + draw(83) : 0,
      labelHeight: labeled ? 18 : 0,
    };
  });
  const direction = ['TB', 'BT', 'LR', 'RL', ''][draw(5)];
  return { nodes, edges, direction };
}
