import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, capture] = process.argv.slice(2);
const output = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-router-constructor-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestNewOVGEdgeRouter$',
  sourceHooks: {
    'ovg_edge_router_test.go': (source) => {
      const order = 'assert.Equal(t, tc.expectedEdgeOrder, router.edges)';
      assert.equal(source.split(order).length, 2);
      return source.replace(
        order,
        order +
          '\n\t\t\tobserveSourceRouterConstructor(t, router, existingRoutes, []geo.Point{*ovgNode1.Point, *ovgNode2.Point})'
      );
    },
  },
});
const prefix = 'TALA_SOURCE_ROUTER_CONSTRUCTOR ';
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 3);
for (const row of rows) {
  assert.deepEqual(row.pointRoutes, [[0], [1]]);
  assert.deepEqual(row.routes, row.original);
  assert(row.original.every((route) => route.points.length === 1));
}
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/route_component/tests/router-constructor.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(
  'Pinned Go built all three router flavors with the original singleton history paths and point occupancy.'
);
