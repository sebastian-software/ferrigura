import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const counts = new Map([
  ['TestOrdinaryRoutesAvoidUnnecessaryContainerWallCrossings', 2],
  ['TestOrdinaryMeshDetourRemovesTwoCrossings', 1],
  ['TestOrdinaryTerminalClearsOutsideLabel', 1],
  ['TestOrdinaryIncidentLabelClearance', 2],
]);
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${[...counts.keys()].join('|')})$`,
  sourceHooks: {
    'ordinary_detours_test.go': (source) => {
      const routes = 'for _, e := range d.Connections {';
      const wall = 'if crossings != tc.wantCrossings {';
      const crossing = 'if n := fanRouteCrossings(d.Connections); n > 1 {';
      const length = 'if length > 353 || len(e.Route) > 4 {';
      assert.equal(source.split(routes).length, 3);
      for (const marker of [wall, crossing, length]) assert.equal(source.split(marker).length, 2);
      return source
        .replaceAll(routes, 'for edgeSlot, e := range d.Connections {')
        .replace(
          wall,
          `emitOrdinaryRouteMetric(t, treeCaptionPacket{
          "kind": "wall", "edge": edgeSlot, "container": tc.container, "crossings": crossings,
        })
        ${wall}`
        )
        .replace(crossing, 'crossings := fanRouteCrossings(d.Connections)\n    if crossings > 1 {')
        .replace(
          'mesh has %d proper crossings, want at most one", n)',
          'mesh has %d proper crossings, want at most one", crossings)'
        )
        .replace(
          length,
          `emitOrdinaryRouteMetric(t, treeCaptionPacket{
          "kind": "mesh", "edge": edgeSlot, "crossings": crossings, "length": length,
          "points": len(e.Route),
        })
        ${length}`
        );
    },
    'ordinary_label_clearance_test.go': (source) => {
      const outside = 'if x+8 > box.TopLeft.X && x-8 < box.TopLeft.X+box.Width {';
      const incident = 'if a.Overlaps(*b) {';
      for (const marker of [outside, incident]) assert.equal(source.split(marker).length, 2);
      return source
        .replace(
          outside,
          `emitOrdinaryRouteMetric(t, treeCaptionPacket{
        "kind": "outsideCaption", "edge": 1, "node": 0, "tip": x, "label": metricBox(box),
      })
      ${outside}`
        )
        .replace(
          incident,
          `emitOrdinaryRouteMetric(t, treeCaptionPacket{
          "kind": "incident", "edges": [2]int{tc.first, tc.second},
          "targets": [2]bool{tc.firstTarget, tc.secondTarget},
          "labels": [2][4]float64{metricBox(a), metricBox(b)},
        })
        ${incident}`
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
const metricPrefix = 'TALA_AUTHORED_ORDINARY_METRIC ';
const rows = [];
let count = 0;
for (const line of output) {
  if (line.startsWith(layoutPrefix)) {
    rows.push(JSON.parse(line.slice(layoutPrefix.length)));
  } else if (line.startsWith(metricPrefix)) {
    const { name, metric } = JSON.parse(line.slice(metricPrefix.length));
    const row = rows.at(-1);
    assert.equal(row.name, name);
    assert(!row.metric);
    row.metric = metric;
    count++;
  }
}
assert.equal(count, rows.length);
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
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/ordinary-routes.json',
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
console.log(`${rows.length} authored ordinary routes match Go.`);
