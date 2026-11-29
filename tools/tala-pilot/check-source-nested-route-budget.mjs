import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, capture] = process.argv.slice(2);
const output = await observeSourceTest(checkout, {
  observer: 'trace-source-nested-route-budget-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^Test(EdgeRoutingNestedWorkBudgetIsSharedAcrossSubgraphs|BestRoutePreservesCancellation)$',
  sourceHooks: {
    'test_helpers_test.go': (source) => {
      const type = 'type cancelAfterErrChecks struct {';
      const poll = 'func (ctx *cancelAfterErrChecks) Err() error {';
      assert.equal(source.split(type).length, 2);
      assert.equal(source.split(poll).length, 2);
      return source
        .replace(type, type + '\n\tbestRouteChecks int')
        .replace(poll, poll + '\n\tctx.bestRouteChecks++');
    },
    'cancellation_test.go': (source) => {
      const call =
        '_, err := router.bestRoute(ctx, source, target, nil, &OVGNode{}, nil, nil, nil)';
      assert.equal(source.split(call).length, 2);
      return source.replace(call, call + '\n\tobserveBestRouteCancellation(ctx, router, err)');
    },
    'edge_routing_stage_resource_test.go': (source) => {
      const first =
        'if _, err := routeEdgesWithResourceGuards(routingCtx, newComponent(1), nil, ovgGuard, maxRouteSearchWorkUnits); err != nil {';
      const cap = 'stageGuard.limit = stageGuard.used + 1';
      const second =
        '_, err = routeEdgesWithResourceGuards(routingCtx, newComponent(100), nil, ovgGuard, maxRouteSearchWorkUnits)';
      const failure =
        't.Fatalf("route second subgraph error = %v, want aggregate stage work limit", err)\n\t}';
      for (const anchor of [first, cap, second, failure])
        assert.equal(source.split(anchor).length, 2);
      return source
        .replace(
          first,
          'componentA := newComponent(1)\n\t' + first.replace('newComponent(1)', 'componentA')
        )
        .replace(cap, cap + '\n\tfirstUsed, firstOvg := stageGuard.used, ovgGuard.work')
        .replace(
          second,
          'componentB := newComponent(100)\n\t' + second.replace('newComponent(100)', 'componentB')
        )
        .replace(
          failure,
          failure +
            '\n\tobserveNestedRouteBudget(t, componentA, componentB, firstUsed, firstOvg, stageGuard, ovgGuard, err)'
        );
    },
  },
});
const prefix = 'TALA_SOURCE_NESTED_ROUTE_BUDGET ';
const rows = output.filter((line) => line.startsWith(prefix));
assert.equal(rows.length, 1);
const result = JSON.parse(rows[0].slice(prefix.length));
assert(result.firstUsed > result.firstOvg && result.firstOvg > 0);
assert.equal(result.limit, result.firstUsed + 1);
if (capture) {
  await writeFile(resolve(capture), JSON.stringify(result) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/route_component/tests/nested-budget.json',
    import.meta.url
  );
  assert.deepEqual(result, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(
  `Go routes the first graph at ${result.firstUsed} aggregate units, then refuses the second at ${result.limit}.`
);

assert.deepEqual(
  output.filter((line) => line.startsWith('TALA_SOURCE_BEST_ROUTE_CANCEL ')),
  ['TALA_SOURCE_BEST_ROUTE_CANCEL polls=2 used=0 EdgeRouting: context canceled']
);
