// Observe the exact hierarchy layouts reached by the pinned D2 tests.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const publicTests = new Map([
  ['TestHorizontalHierarchyKeepsContainerDimensions', 4],
  ['TestHierarchyLabelSpacingUsesItsOwnRankBoundary', 4],
  ['TestHierarchyReservesFullExtentOfLargeEdgeLabel', 2],
  ['TestReversedHierarchyPreservesLabeledBlockInteriors', 4],
  ['TestCompactHierarchyBranchSpacing', 8],
  ['TestSingleEdgeRankClearance', 3],
  ['TestCompactHierarchyPreservesCrossingFreeRoutes', 1],
  ['TestHierarchySeparatesMultilineEdgeLabels', 8],
  ['TestHierarchyFanDistinctArrivalsAndCapacity', 6],
  ['TestMoveStraightLaneToClearDuplicateReceiverPort', 1],
  ['TestCompactHierarchyKeepsSharedRouteDeparture', 1],
]);
const internalTests = new Map([
  ['TestHierarchyNearFollowsRequestedRank', 24],
  ['TestHierarchyScopePreservesDirectedRanks', 6],
  ['TestDirectedSplitJoinExtentFallback', 6],
]);
const prefix = 'TALA_AUTHORED_HIERARCHY ';
const observer = 'trace-source-authored-tree-captions-test.go.txt';
function instrumentInternal(source) {
  const statement = 'if err := Layout(t.Context(), g, &Options{Seeds: []int64{1}}); err != nil {';
  assert.equal(source.split(statement).length, 2);
  return source.replace(
    statement,
    `input := authoredHierarchyInput(g)
    layoutErr := Layout(t.Context(), g, &Options{Seeds: []int64{1}})
    emitInternalHierarchyLayout(t, g, []int64{1}, input, layoutErr)
    if err := layoutErr; err != nil {`
  );
}
const outputs = await Promise.all([
  observeSourceTest(d2, {
    observer,
    testPattern: `^(${[...publicTests.keys()].join('|')})$`,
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
  }),
  observeSourceTest(d2, {
    observer,
    observerPackage: 'd2talalayout',
    testPattern: `^(${[...internalTests.keys()].join('|')})$`,
    sourceHooks: {
      'hierarchy_near_test.go': instrumentInternal,
      'hierarchy_scope_test.go': (source) => {
        const statement = 'err = Layout(t.Context(), g, &Options{Seeds: tc.seeds})';
        assert.equal(source.split(statement).length, 2);
        return instrumentInternal(source).replace(
          statement,
          `input := authoredHierarchyInput(g)
          ${statement}
          emitInternalHierarchyLayout(t, g, tc.seeds, input, err)`
        );
      },
    },
  }),
]);
const rows = outputs
  .flat()
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const row of rows) {
  const { graph } = row.scenario.input;
  for (const object of [graph, ...graph.nodes]) {
    const direction = directions[object.direction];
    if (direction) object.direction = direction;
    else delete object.direction;
  }
  if (row.layoutError) {
    const extent =
      /Dimensions w:([\d.]+), h:([\d.]+) reached after stage PreprocessHierarchies/.exec(
        row.layoutError
      );
    assert(extent, row.layoutError);
    row.dimensions = extent.slice(1).map(Number);
    delete row.layoutError;
  }
}
for (const [name, count] of [...publicTests, ...internalTests]) {
  assert.equal(rows.filter((row) => row.name.split('/')[0] === name).length, count, name);
}
const accepted = rows.filter(({ dimensions }) => !dimensions);
const refused = rows.filter(({ dimensions }) => dimensions);
assert.equal(refused.length, 2);
const program = resolve(native);
const actual = JSON.parse(
  execFileSync(program, ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 16_000_000,
    input: JSON.stringify(accepted.map(({ scenario }) => scenario)),
  })
);
assert.equal(actual.length, accepted.length);
for (const [index, { name, boxes, routes, nodeLabels, edgeLabels }] of accepted.entries()) {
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
for (const { name, scenario } of refused) {
  const result = spawnSync(program, ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify([scenario]),
  });
  assert.ifError(result.error);
  assert.equal(result.status, 1, name);
  assert.equal(result.stderr.trim(), 'Error: WorkLimit', name);
}
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/hierarchy-geometry.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(
  `${accepted.length} authored hierarchy layouts and ${refused.length} dimension failures match Go.`
);
