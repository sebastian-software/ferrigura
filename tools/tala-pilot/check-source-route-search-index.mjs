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
const prefix = 'TALA_SOURCE_ROUTE_SEARCH_INDEX ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-route-search-index-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestRouteSearchIndexMatchesMaps$',
  sourceHooks: {
    'route_search_index_test.go': (code) => {
      const anchors = [
        [
          'for range 200 {',
          'witness := newPilotRouteIndex(ovg, stray, allEdges)\n\t\tfor operation := range 200 {',
        ],
        ['route := &Route{}', 'route := &Route{}\n\t\t\twitness.routes[route] = uint64(operation)'],
        [
          'if got, want := router.routesAtNode',
          'witness.membership(router.routesAtNode(node))\n\t\t\tif got, want := router.routesAtNode',
        ],
        [
          'if got, want := router.routesAtPoint',
          'witness.point(point)\n\t\t\twitness.membership(router.routesAtPoint(point))\n\t\t\tif got, want := router.routesAtPoint',
        ],
        [
          'if router.hasPointRoutes()',
          'witness.flag(router.hasPointRoutes())\n\t\tif router.hasPointRoutes()',
        ],
        [
          '_, wantNearby := nearby[edge]',
          'witness.flag(router.isNearbyEdge(edge))\n\t\t\twitness.flag(router.crossings.isCrossed(edge))\n\t\t\twitness.membership(router.overlappingRoutesOf(edge))\n\t\t\t_, wantNearby := nearby[edge]',
        ],
        [
          'if router.crossings.crossedCount() !=',
          'witness.report(trial, router)\n\t\tif router.crossings.crossedCount() !=',
        ],
      ];
      for (const [anchor, replacement] of anchors) {
        assert.equal(code.split(anchor).length, 2, anchor);
        code = code.replace(anchor, replacement);
      }
      return code;
    },
  },
});
assert(source.some((line) => line.startsWith('--- PASS: TestRouteSearchIndexMatchesMaps ')));
const expected = receipts(source);
assert.equal(expected.length, 100);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/routing_history/index-receipts.txt',
  import.meta.url
);
if (capture) {
  await writeFile(resolve(capture), expected.join('\n') + '\n');
} else {
  assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));
}
if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_route_search_index_matches_original_maps', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_ROUTE_SEARCH_INDEX_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(
  `${action} on 100 original search indexes, 20,000 insertions and 5,000 raw point probes.`
);
