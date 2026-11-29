// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_INJECTED_ROUTES ';
function rows(lines) {
  return lines.flatMap((line) => {
    const index = line.indexOf(prefix);
    return index < 0 ? [] : [JSON.parse(line.slice(index + prefix.length))];
  });
}
function instrument(source, name, flavor, ovg) {
  const start = source.indexOf(`func ${name}(`);
  const end = source.indexOf('\nfunc ', start + 1);
  assert(start >= 0 && end > start);
  const method = source.slice(start, end);
  const marker = '\n\trequireRouteAvoidsNode(t, selected, unrelated)';
  assert.equal(method.split(marker).length, 2);
  return (
    source.slice(0, start) +
    method.replace(
      marker,
      marker + `\n\tobserveInjectedRouteIndex(t, "${flavor}", graph, ${ovg})`
    ) +
    source.slice(end)
  );
}
const expected = rows(
  await observeSourceTest(checkout, {
    observer: 'trace-source-injected-route-index-test.go.txt',
    packageName: 'routing',
    testPattern:
      '^(TestRouteAdditionalEdgesIndexesInjectedRouteNodes|TestRouteEdgesDoesNotAliasInjectedOVGNodes)$',
    sourceHooks: {
      'standalone_router_test.go': (source) =>
        instrument(
          instrument(
            source,
            'TestRouteAdditionalEdgesIndexesInjectedRouteNodes',
            'additional',
            'ovg'
          ),
          'TestRouteEdgesDoesNotAliasInjectedOVGNodes',
          'standalone',
          'nil'
        ),
    },
  })
);
const output = execFileSync(resolve(native), ['injected_indices', '--nocapture'], {
  encoding: 'utf8',
  env: { ...process.env, TALA_SOURCE_INJECTED_ROUTES: '1' },
});
const actual = new Map(rows(output.split('\n')).map((row) => [row.name, row]));
assert.deepEqual(
  expected.map(({ name }) => name),
  ['additional', 'standalone']
);
assert.equal(actual.size, expected.length);
function compareReceipt(row) {
  row.vertices?.forEach(({ index }, appended) => assert.equal(index, appended, row.name));
  // Go appends some ordinary boundary vertices while ranging over its port
  // owner map. Check actual append indices in each runtime, then compare the
  // complete coordinate inventory without depending on a Go map permutation.
  return { ...row, vertices: row.vertices?.map(({ point }) => point.join(',')).sort() ?? null };
}
for (const row of expected) {
  assert.deepEqual(compareReceipt(actual.get(row.name)), compareReceipt(row), row.name);
}
console.log(
  `Matched ${expected[0].vertices.length} indexed visibility vertices and both sets of routes from pinned Go.`
);
