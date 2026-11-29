import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const tests = [
  'TestParallelReturnsKeepWorkflowDirection',
  'TestParallelReturnsRetainBetterCompletedDrawing',
];
const clearances = await observeSourceTest(d2, {
  observer: 'trace-source-port-clearance-test.go.txt',
  testPattern: '^TestPortClearanceChecksEachPairAtMixedPeer$',
  sourceHooks: {
    'placement_port_clearance_test.go': (source) => {
      const populate = 'preservesPortClearance(guard, before, peer(tt.x))';
      const bounded = 'preservesPortClearance(guard, before, before)';
      assert.equal(source.split(populate).length, 2);
      assert.equal(source.split(bounded).length, 2);
      return source
        .replace(populate, 'observeMixedPeerClearance(t, guard, 100, before, peer(tt.x))')
        .replace(bounded, 'observeMixedPeerClearance(t, guard, 1, before, before)');
    },
  },
});
const directions = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
  sourceHooks: {
    'large_routing_test.go': (source) => {
      const statement =
        'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
      assert.equal(source.split(statement).length, 2);
      return source.replace(
        statement,
        `input := authoredHierarchyInput(g)
        if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil {
          return err
        }
        emitAuthoredHierarchyLayout(t, g, seed, input)
        return nil`
      );
    },
  },
});
const readRows = (lines, prefix) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const ports = readRows(clearances, 'TALA_MIXED_PEER_CLEARANCE ');
const layouts = readRows(directions, 'TALA_AUTHORED_HIERARCHY ');
assert.equal(ports.length, 4);
assert.deepEqual(
  layouts.map((row) => row.name),
  [tests[0], tests[0], tests[1]]
);
for (const row of layouts) {
  const { graph } = row.scenario.input;
  const orientations = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
  for (const object of [graph, ...graph.nodes]) {
    const axis = orientations[object.direction];
    if (axis) object.direction = axis;
    else delete object.direction;
  }
}
const receipt = { ports, layouts };
if (capture) {
  await writeFile(resolve(capture), JSON.stringify(receipt) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/placement_axes/testdata/named-agreement.json',
    import.meta.url
  );
  assert.deepEqual(receipt, JSON.parse(await readFile(fixture, 'utf8')));
}

const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(layouts.map(({ scenario }) => scenario)),
  })
);
assert.equal(actual.length, layouts.length);
for (const [index, { name, boxes, routes, nodeLabels, edgeLabels }] of layouts.entries()) {
  const { objects, edges, edgeLabelSizes } = actual[index];
  assert.deepEqual(
    objects.map(({ topLeft, size }) => [...topLeft, ...size]),
    boxes,
    name
  );
  assert.deepEqual(
    edges.map(({ points }) => points.map(({ x, y }) => [x, y])),
    routes,
    name
  );
  assert.deepEqual(
    objects.map(({ labelPosition, iconPosition, labelSize }) => ({
      labelPosition,
      iconPosition,
      labelSize,
    })),
    nodeLabels,
    name
  );
  assert.deepEqual(
    edges.map(({ isCurve, labelPosition, labelPercentage }, edge) => ({
      isCurve,
      labelPosition,
      labelPercentage,
      labelSize: edgeLabelSizes[edge],
    })),
    edgeLabels,
    name
  );
}
console.log(
  `${layouts.length} authored direction-agreement layouts match Go. Observed ${ports.length} mixed-peer clearance outcomes and work charges.`
);
