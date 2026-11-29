import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const counts = new Map([
  ['TestStraightBundleLabelClearance', 5],
  ['TestReciprocalEndpointLabelClearance', 2],
]);
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${[...counts.keys()].join('|')})$`,
  sourceHooks: {
    'labeled_lane_test.go': (source) => {
      const main = 'for j, other := range diagram.Connections {';
      const terminal = 'if a.Overlaps(*b) {';
      for (const statement of [main, terminal]) assert.equal(source.split(statement).length, 2);
      return source
        .replace(
          main,
          `emitAuthoredLaneLabel(t, i, nil, box)
        ${main}`
        )
        .replace(
          terminal,
          `emitAuthoredLaneLabel(t, 0, new(false), a)
          emitAuthoredLaneLabel(t, 1, new(true), b)
          ${terminal}`
        );
    },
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
const layoutPrefix = 'TALA_AUTHORED_HIERARCHY ';
const labelPrefix = 'TALA_AUTHORED_LANE_LABEL ';
const rows = [];
let labelCount = 0;
for (const line of output) {
  if (line.startsWith(layoutPrefix)) {
    rows.push({ ...JSON.parse(line.slice(layoutPrefix.length)), captions: [] });
  } else if (line.startsWith(labelPrefix)) {
    const { name, ...caption } = JSON.parse(line.slice(labelPrefix.length));
    const row = rows.at(-1);
    assert.equal(row.name, name);
    row.captions.push(caption);
    labelCount++;
  }
}
assert.equal(labelCount, 19);
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const row of rows) {
  const { graph } = row.scenario.input;
  for (const scope of [graph, ...graph.nodes]) {
    const direction = directions[scope.direction];
    if (direction) scope.direction = direction;
    else delete scope.direction;
  }
}
for (const [name, count] of counts) {
  assert.equal(rows.filter((row) => row.name.split('/')[0] === name).length, count, name);
}
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/labeled-lanes.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ scenario }) => scenario)),
  })
);
assert.equal(actual.length, rows.length);
for (const [index, { name, boxes, routes, nodeLabels, edgeLabels }] of rows.entries()) {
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
console.log(`${rows.length} authored label lane layouts match Go.`);
