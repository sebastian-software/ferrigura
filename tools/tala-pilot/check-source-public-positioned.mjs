// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_PUBLIC_POSITIONED ';

function observeAfterRoute(source, test, routeCall, observation) {
  const start = source.indexOf(`func ${test}(`);
  assert(start >= 0);
  const following = source.indexOf('\nfunc ', start + 1);
  const end = following >= 0 ? following : source.length;
  const body = source.slice(start, end);
  assert.equal(body.split(routeCall).length, 2);
  return (
    source.slice(0, start) + body.replace(routeCall, routeCall + observation) + source.slice(end)
  );
}

const observations = await observeSourceTest(checkout, {
  observer: 'trace-source-public-positioned-test.go.txt',
  testPattern:
    '^(TestRouteEdgesPreservesUnselectedRouteGeometry|TestRouteEdgesAvoidsExistingLabelGeometry)$',
  sourceHooks: {
    'adapter_test.go': (source) =>
      observeAfterRoute(
        source,
        'TestRouteEdgesPreservesUnselectedRouteGeometry',
        'if err := RouteEdges(t.Context(), g, []*d2graph.Edge{selected}); err != nil {\n\t\tt.Fatal(err)\n\t}',
        '\n\tobservePublicPositionedTest(t, "retained-curve", g)'
      ),
    'reroute_label_geometry_test.go': (source) =>
      observeAfterRoute(
        source,
        'TestRouteEdgesAvoidsExistingLabelGeometry',
        'if err := RouteEdges(t.Context(), graph, []*d2graph.Edge{added}); err != nil {\n\t\t\t\t\tt.Fatal(err)\n\t\t\t\t}',
        '\n\t\t\t\tobservePublicPositionedTest(t, fmt.Sprintf("reverse=%t/percentage=%g", reverse, percentage), graph)'
      ),
  },
});

function receipts(lines) {
  const parsed = lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(parsed.length, 7);
  assert.equal(new Set(parsed.map(({ name }) => name)).size, parsed.length);
  return parsed;
}

const actualOutput = execFileSync(
  resolve(nativeTests),
  ['positioned_routes::tests::', '--nocapture', '--test-threads=1'],
  {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_PUBLIC_POSITIONED: '1' },
  }
);
const actualLines = actualOutput.split('\n').map((line) => {
  const marker = line.indexOf(prefix);
  return marker < 0 ? line : line.slice(marker);
});
const actual = new Map(receipts(actualLines).map((row) => [row.name, row]));
for (const row of receipts(observations)) assert.deepEqual(actual.get(row.name), row, row.name);
console.log(
  `Matched ${actual.size} public selected-route results against the original pinned Go tests.`
);
