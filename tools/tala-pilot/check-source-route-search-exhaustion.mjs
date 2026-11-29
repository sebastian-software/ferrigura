import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, capture] = process.argv.slice(2);
const index = 'TestAddRouteWorkLimitStopsAfterRealIndexing';
const unpublished = 'TestRouteSearchLimitPreservesGraphRoutes';
const output = await observeSourceTest(checkout, {
  observer: 'trace-source-route-search-exhaustion-test.go.txt',
  packageName: 'routing',
  testPattern: `^(${index}|${unpublished})$`,
  sourceHooks: {
    'route_search_resource_test.go': (source) => {
      const add = '\terr = router.addRoute(route)\n\trequireRouteSearchLimit(t, err)';
      const budget =
        '_, err := routeEdgesWithSearchWorkLimit(ctx, graph, nil, 5_000)\n\trequireRouteSearchLimit(t, err)\n\tsamples := telemetry.snapshot()';
      assert.equal(source.split(add).length, 2);
      assert.equal(source.split(budget).length, 2);
      return source
        .replace(add, add + '\n\tobserveExhaustedRouteIndex(t, router, nodes, start, err)')
        .replace(budget, budget + '\n\tobserveRouteSearchUnpublished(t, edge, samples, err)');
    },
  },
});
const prefix = 'TALA_SOURCE_ROUTE_SEARCH_EXHAUSTION ';
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.deepEqual(
  rows.map(({ name }) => name),
  [index, unpublished]
);
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/route_component/tests/search-exhaustion.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(
  'Pinned Go exhausts route work after indexing points and preserves all published routes at the outer bound.'
);
