// Observe the exact hierarchy layouts reached by the pinned D2 tests.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const tests = new Map([
  ['TestHorizontalHierarchyKeepsContainerDimensions', 4],
  ['TestHierarchyLabelSpacingUsesItsOwnRankBoundary', 4],
  ['TestHierarchyReservesFullExtentOfLargeEdgeLabel', 2],
  ['TestReversedHierarchyPreservesLabeledBlockInteriors', 4],
  ['TestCompactHierarchyBranchSpacing', 8],
  ['TestSingleEdgeRankClearance', 3],
  ['TestCompactHierarchyPreservesCrossingFreeRoutes', 1],
]);
const prefix = 'TALA_AUTHORED_HIERARCHY ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${[...tests.keys()].join('|')})$`,
  sourceHooks: {
    'large_routing_test.go': (source) => {
      const statement = 'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
      assert.equal(source.split(statement).length, 2);
      return source.replace(statement, `input := authoredHierarchyInput(g)
        if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil {
          return err
        }
        emitAuthoredHierarchyLayout(t, g, seed, input)
        return nil`);
    },
  },
});
const rows = output.filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const { scenario } of rows) {
  const { graph } = scenario.input;
  for (const object of [graph, ...graph.nodes]) {
    const direction = directions[object.direction];
    if (direction) object.direction = direction;
    else delete object.direction;
  }
}
for (const [name, count] of tests) {
  assert.equal(rows.filter((row) => row.name.split('/')[0] === name).length, count, name);
}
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
if (capture) {
  await writeFile(resolve(capture), '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/hierarchy-geometry.json',
    import.meta.url,
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(`${rows.length} authored hierarchy layouts match Go boxes, routes and captions.`);
