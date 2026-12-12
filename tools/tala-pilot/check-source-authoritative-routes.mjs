// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const inputPrefix = 'TALA_SOURCE_AUTHORITATIVE_ROUTES_INPUT ';
const expectedPrefix = 'TALA_SOURCE_AUTHORITATIVE_ROUTES_EXPECTED ';
const routePrefix = 'TALA_SOURCE_SELECTED_ADDITIONAL_EXPECTED ';
const standalonePrefix = 'TALA_SOURCE_STANDALONE_EXPECTED ';
const observations = await observeSourceTest(checkout, {
  observer: 'trace-source-authoritative-routes-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^(TestPilotAuthoritativeRoutes|TestRouteEdgesPreservesUnselectedRoutes|TestOVGBuildLimitsPreserveSuccessfulOutputOrder|TestRouteEdgesResourceFailurePreservesSelectedRoute)$',
  sourceHooks: {
    'ovg_edge_router.go'(source) {
      const marker = 'if n := router.labelBoxes.nodes[hit]; n != gSource && n != gTarget {';
      assert.equal(source.split(marker).length, 2);
      return source.replace(marker, marker + '\n\t\t\t\t\t\tobserveSelectedNodeCaptionHit(ctx)');
    },
    'coordinator.go'(source) {
      const start = source.indexOf('func routeAdditionalEdgesWithResourceLimits(');
      const end = source.indexOf('\n// For Trees,', start);
      assert(start >= 0 && end > start);
      let method = source.slice(start, end);
      const before = '\n\tguard := ovg.buildGuard';
      const after = '\n\t// cache these ahead of time';
      assert.equal(method.split(before).length, 2);
      assert.equal(method.split(after).length, 2);
      method = method.replace(
        before,
        before + '\n\tauthoritativeBefore := observeAuthoritativeBaseline(guard, ovg)'
      );
      method = method.replace(
        after,
        '\n\tobserveAuthoritativeRoutes(ctx, authoritativeBefore, guard, ovg, existingRoutes, searchEdges)\n' +
          after
      );
      const compare = '\n\t\t\t\tleastDistance = response.Distance';
      assert.equal(method.split(compare).length, 2);
      method = method.replace(
        'var bestRoutes []*Route',
        'var bestFlavor RouteGenerationFlavor\n\tvar bestRoutes []*Route'
      );
      method = method.replace(compare, compare + '\n\t\t\t\tbestFlavor = flavor');
      const finish = '\n\treturn ovg, nil';
      assert.equal(method.split(finish).length, 2);
      method = method.replace(
        finish,
        '\n\tobserveAdditionalRouteResult(ctx, g, bestFlavor, leastDistance)' + finish
      );
      return source.slice(0, start) + method + source.slice(end);
    },
  },
});
const rows = (prefix) =>
  observations
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const input = rows(inputPrefix);
const expected = rows(expectedPrefix);
const routed = rows(routePrefix);
const standalone = rows(standalonePrefix);
assert.equal(standalone.length, 10);
assert.equal(input.length, 9);
assert.deepEqual(
  input.map(({ name }) => name),
  expected.map(({ name }) => name)
);
assert.deepEqual(
  input.map(({ name }) => name),
  routed.map(({ name }) => name)
);
const directory = mkdtempSync(join(tmpdir(), 'tala-source-authoritative-routes-'));
try {
  const file = join(directory, 'cases.json');
  writeFileSync(file, JSON.stringify(input));
  if (process.env.TALA_AUTHORITATIVE_RECEIPT)
    writeFileSync(
      process.env.TALA_AUTHORITATIVE_RECEIPT,
      JSON.stringify({ input, expected, routed, standalone })
    );
  const output = execFileSync(
    resolve(nativeTests),
    ['source_authoritative_routes_match_pinned_go', '--nocapture', '--ignored'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_AUTHORITATIVE_CASES: file },
    }
  );
  const lines = output.split('\n');
  const actual = lines
    .filter((line) => line.startsWith(expectedPrefix))
    .map((line) => JSON.parse(line.slice(expectedPrefix.length)));
  assert.equal(actual.length, expected.length);
  for (const [index, row] of expected.entries()) assert.deepEqual(actual[index], row, row.name);
  const actualRoutes = lines
    .filter((line) => line.startsWith(routePrefix))
    .map((line) => JSON.parse(line.slice(routePrefix.length)));
  assert.equal(actualRoutes.length, routed.length);
  for (const [index, row] of routed.entries()) assert.deepEqual(actualRoutes[index], row, row.name);
  const actualStandalone = lines
    .filter((line) => line.startsWith(standalonePrefix))
    .map((line) => JSON.parse(line.slice(standalonePrefix.length)));
  assert.equal(actualStandalone.length, standalone.length);
  for (const [index, row] of standalone.entries())
    assert.deepEqual(actualStandalone[index], row, row.name);
} finally {
  rmSync(directory, { recursive: true, force: true });
}
console.log(
  `Matched ${expected.length} OVG preparations, ${routed.length} selected searches, and ${standalone.length} standalone routing results against pinned Go.`
);
