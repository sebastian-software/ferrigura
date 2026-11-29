// Observe the native result of each real TALA call made by the pinned D2 tests.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const tests = [
  'TestCompoundSeparatesFixedExteriorCaptions',
  'TestCompoundFitsAuthoredExteriorIcon',
  'TestCompoundKeepsCenteredTitleClearOfChild',
  'TestCompoundCircleHonorsAuthoredHeight',
  'TestCenteredTitleUsesRoomInsideNeighboringFrames',
  'TestCompoundSquareCentersTitleUsingItsFittedSide',
  'TestAuthoredFrameFitsOnePlainTile',
  'TestExteriorFrameIconLeavesInnerMarginsAvailable',
  'TestAnchoredCaptionUsesSpaceInsideTheExistingFrame',
  'TestIsolatedOvalClearsTitleWithoutGrowing',
  'TestIsolatedFrameClearsCenteredIconOnlyWithRoom',
  'TestFramePreservesTilePositionWhenNestedLayoutHidesAnEdge',
  'TestTreeImageUsesItsBodyForIcon',
];
const prefix = 'TALA_AUTHORED_COMPOUND_DECORATION ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
  sourceHooks: {
    'large_routing_test.go': (source) => {
      const statement = 'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
      assert.equal(source.split(statement).length, 2);
      const router = 'return d2talalayout.RouteEdges, nil';
      assert.equal(source.split(router).length, 2);
      return source.replace(statement, `input := compoundDecorationInput(g)
        if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil {
          return err
        }
        emitCompoundDecorationLayout(t, g, seed, input)
        return nil`).replace(router, `return func(ctx context.Context, g *d2graph.Graph, selected []*d2graph.Edge) error {
          scenario, before := captureCompoundDecorationRouteInput(g, selected)
          err := d2talalayout.RouteEdges(ctx, g, selected)
          if err == nil {
            emitCompoundDecorationRoutes(t, g, scenario, before)
          }
          return err
        }, nil`);
    },
  },
});
const rows = output.filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));


const routePrefix = 'TALA_AUTHORED_COMPOUND_ROUTING ';
const routeRows = output.filter((line) => line.startsWith(routePrefix))
  .map((line) => JSON.parse(line.slice(routePrefix.length)));
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const row of [...rows, ...routeRows]) {
  const { graph } = row.scenario.input;
  for (const object of [graph, ...graph.nodes]) {
    const direction = directions[object.direction];
    if (direction) object.direction = direction;
    else delete object.direction;
  }
  if (row.objectIds) assert.deepEqual(graph.nodes.map(({ id }) => id), row.objectIds, row.name);
}
const fixture = new URL(
  '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/compound-decoration.json',
  import.meta.url,
);
assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
const actual = JSON.parse(execFileSync(resolve(native), ['--source-authored-layout'], {
  encoding: 'utf8', timeout: 60_000, input: JSON.stringify(rows.map(({ scenario }) => scenario)),
}));
assert.equal(actual.length, rows.length);
for (const [index, { name, boxes, routes, nodeLabels, edgeLabels }] of rows.entries()) {
  const { objects, edges, edgeLabelSizes } = actual[index];
  assert.deepEqual(objects.map(({ topLeft, size }) => [...topLeft, ...size]), boxes, name);
  assert.deepEqual(edges.map(({ points }) => points.map(({ x, y }) => [x, y])), routes, name);
  assert.deepEqual(objects.map(({ labelPosition, iconPosition, labelSize }) => ({
    labelPosition, iconPosition, labelSize,
  })), nodeLabels, name);
  assert.deepEqual(edges.map(({ isCurve, labelPosition, labelPercentage }, edge) => ({
    isCurve, labelPosition, labelPercentage, labelSize: edgeLabelSizes[edge],
  })), edgeLabels, name);
}
console.log(`${rows.length} authored compound decoration layouts match Go boxes, routes and anchors.`);

const routesFixture = new URL(
  '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/compound-routes.json',
  import.meta.url,
);
assert.deepEqual(routeRows, JSON.parse(await readFile(routesFixture, 'utf8')));
const routed = JSON.parse(execFileSync(resolve(native), ['--source-authored-positioned'], {
  encoding: 'utf8', timeout: 60_000, input: JSON.stringify(routeRows.map(({ scenario }) => scenario)),
}));
assert.equal(routed.length, routeRows.length);
for (const [index, { name, expected }] of routeRows.entries()) {
  assert.deepEqual(routed[index], expected, name);
}
console.log(`${routeRows.length} authored partial-layout reroutes match Go.`);
