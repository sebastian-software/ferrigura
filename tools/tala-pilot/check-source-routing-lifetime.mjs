// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(
  checkout && (nativeTests || capture),
  'Pass the pinned D2 checkout and native test executable.'
);
const routePrefix = 'TALA_SOURCE_ROUTING_LIFETIME ';
const boundPrefix = 'TALA_SOURCE_ROUTING_BOUND ';
const receipts = (lines, prefix) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });

function instrument(code, anchors) {
  for (const [anchor, replacement] of anchors) {
    assert.equal(code.split(anchor).length, 2, anchor);
    code = code.replace(anchor, replacement);
  }
  return code;
}

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-routing-lifetime-test.go.txt',
  packageName: 'routing',
  testPattern: '^(TestRouteSearchScratchCleanAfterRelease|TestPooledRouteScratchIsBounded)$',
  sourceHooks: {
    'route_search_scratch_test.go': (code) =>
      instrument(code, [
        [
          'for _, edge := range graph.Edges {\n\t\t\tif _, _, err := router.search(context.Background(), edge); err != nil {\n\t\t\t\tt.Fatal(err)\n\t\t\t}\n\t\t}',
          `routes := make([]pilotReleasedRoute, 0, len(graph.Edges))
        for _, edge := range graph.Edges {
          route, cost, err := router.search(context.Background(), edge)
          if err != nil {
            t.Fatal(err)
          }
          routes = append(routes, pilotReleasedSearchRoute(route, cost))
        }`,
        ],
        [
          'router.releaseSearchScratch()\n\t\tif scratch == nil',
          'router.releaseSearchScratch()\n\t\tpilotReleasedSearchGraph(t, trial, router, scratch, routes)\n\t\tif scratch == nil',
        ],
      ]),
    'pool_bounds_test.go': (code) =>
      instrument(code, [
        [
          'if got, want := scratch.retainable()',
          'pilotScratchNodeRetention(nodes, scratch.retainable())\n\t\tif got, want := scratch.retainable()',
        ],
        [
          'scratch.queue.items = make([]priorityQueueItem, 0, maxPooledRouteSearchNodes+1)',
          'scratch.queue.items = make([]priorityQueueItem, 0, maxPooledRouteSearchNodes+1)\n\tpilotScratchRetention("queue", scratch.retainable())',
        ],
        [
          'if !lines.retainable()',
          'pilotScratchRetention("empty-line", lines.retainable())\n\tif !lines.retainable()',
        ],
        [
          'lines.eligible = make([]*OVGNode, 0, maxPooledRouteSearchNodes+1)',
          'lines.eligible = make([]*OVGNode, 0, maxPooledRouteSearchNodes+1)\n\tpilotScratchRetention("eligible", lines.retainable())',
        ],
        [
          'lines.vertical.nodes = make([]*OVGNode, maxPooledRouteSearchNodes+1)',
          'lines.vertical.nodes = make([]*OVGNode, maxPooledRouteSearchNodes+1)\n\tpilotScratchRetention("vertical", lines.retainable())',
        ],
      ]),
  },
});
for (const original of [
  'TestRouteSearchScratchCleanAfterRelease',
  'TestPooledRouteScratchIsBounded',
]) {
  assert(source.some((line) => line.startsWith(`--- PASS: ${original} `)));
}
const expected = receipts(source, routePrefix);
assert.equal(expected.length, 20);
const bounds = receipts(source, boundPrefix);
assert.deepEqual(bounds, [
  '100 true',
  '8192 true',
  '8193 false',
  'queue false',
  'empty-line true',
  'eligible false',
  'vertical false',
]);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/route_component/tests/routing-lifetime.jsonl',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_weighted_scratch_release_matches_go', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_ROUTING_LIFETIME_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n'), routePrefix), expected);
  const nativeBounds = [
    'route_search_scratch_retains_only_bounded_native_buffers',
    'source_ovg_line_pool_rejects_oversized_eligible_and_vertical_buffers',
  ].flatMap((name) => {
    const result = execFileSync(resolve(nativeTests), [name, '--nocapture'], {
      encoding: 'utf8',
      timeout: 60_000,
    });
    assert.match(result, /test result: ok\. 1 passed;/);
    return receipts(result.split('\n'), boundPrefix);
  });
  assert.deepEqual(nativeBounds, bounds);
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(
  `${action} on ${expected.length} original weighted routers and seven retention decisions.`
);
