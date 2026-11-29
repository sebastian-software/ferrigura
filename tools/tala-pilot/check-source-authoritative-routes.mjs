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
const observations = await observeSourceTest(checkout, {
  observer: 'trace-source-authoritative-routes-test.go.txt',
  packageName: 'routing',
  testPattern: '^(TestPilotAuthoritativeRoutes|TestRouteEdgesPreservesUnselectedRoutes)$',
  sourceHooks: {
    'coordinator.go'(source) {
      const start = source.indexOf('func routeAdditionalEdgesWithResourceLimits(');
      const end = source.indexOf('\n// For Trees,', start);
      assert(start >= 0 && end > start);
      let method = source.slice(start, end);
      const before = '\n\tguard := ovg.buildGuard';
      const after = '\n\t// cache these ahead of time';
      assert.equal(method.split(before).length, 2);
      assert.equal(method.split(after).length, 2);
      method = method.replace(before, before + '\n\tauthoritativeBefore := observeAuthoritativeBaseline(guard, ovg)');
      method = method.replace(after, '\n\tobserveAuthoritativeRoutes(ctx, authoritativeBefore, guard, ovg, existingRoutes, searchEdges)\n' + after);
      return source.slice(0, start) + method + source.slice(end);
    },
  },
});
const rows = (prefix) => observations.filter((line) => line.startsWith(prefix)).map((line) => JSON.parse(line.slice(prefix.length)));
const input = rows(inputPrefix);
const expected = rows(expectedPrefix);
assert.equal(input.length, 8);
assert.deepEqual(input.map(({ name }) => name), expected.map(({ name }) => name));
const directory = mkdtempSync(join(tmpdir(), 'tala-source-authoritative-routes-'));
try {
  const file = join(directory, 'cases.json');
  writeFileSync(file, JSON.stringify(input));
  if (process.env.TALA_AUTHORITATIVE_RECEIPT) writeFileSync(process.env.TALA_AUTHORITATIVE_RECEIPT, JSON.stringify({ input, expected }));
  const output = execFileSync(resolve(nativeTests), ['source_authoritative_routes_match_pinned_go', '--nocapture'], {
    encoding: 'utf8', env: { ...process.env, TALA_SOURCE_AUTHORITATIVE_CASES: file },
  });
  const actual = output.split('\n').filter((line) => line.startsWith(expectedPrefix)).map((line) => JSON.parse(line.slice(expectedPrefix.length)));
  assert.equal(actual.length, expected.length);
  for (const [index, row] of expected.entries()) assert.deepEqual(actual[index], row, row.name);
} finally {
  rmSync(directory, { recursive: true, force: true });
}
console.log(`Matched ${expected.length} authoritative-route OVG preparations against pinned Go.`);
