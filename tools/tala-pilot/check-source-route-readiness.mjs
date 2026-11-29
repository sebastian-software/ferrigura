// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const [routing, packing] = await Promise.all([
  observeSourceTest(checkout, {
    observer: 'trace-source-route-readiness-test.go.txt',
    packageName: 'engine',
    testPattern: '^TestAllEdgesHaveCompleteRoutes$',
    sourceHooks: {
      'pipeline_correctness_test.go': (source) => {
        const next = '\n}\n\nfunc TestRunAllStagesStopsAfterCancellation';
        assert.equal(source.split(next).length, 2);
        return source.replace(next, '\n\tobserveOriginalRouteReadiness(t)' + next);
      },
    },
  }),
  observeSourceTest(checkout, {
    observer: 'trace-source-malformed-packed-route-test.go.txt',
    packageName: 'packing',
    testPattern: '^TestPackRejectsMalformedRoute$',
    sourceHooks: {
      'correctness_test.go': (source) => {
        const check = 'if err == nil || !strings.Contains(err.Error(), test.want) {';
        assert.equal(source.split(check).length, 2);
        return source.replace(
          check,
          'observeOriginalMalformedPackRoute(t, graph, from, fromTopLeft, fromTopLeftValue, test.name, test.want)\n\t\t\t' +
            check
        );
      },
    },
  }),
]);
const records = (lines) =>
  lines
    .flatMap((line) => {
      const observed = /TALA_SOURCE_(ROUTE_READINESS|PACK_MALFORMED_ROUTE) .*$/u.exec(line);
      return observed ? [observed[0]] : [];
    })
    .sort();
const expected = records([...routing, ...packing]);
assert.equal(expected.length, 6);
const native = execFileSync(
  resolve(nativeTests),
  [
    'source_route_readiness_checks_original_empty_complete_partial_and_null_cases',
    'source_pack_rejects_original_single_and_null_routes_atomically',
    '--nocapture',
    '--test-threads=1',
  ],
  { encoding: 'utf8' }
);
assert.match(native, /test result: ok\. 2 passed;/);
assert.deepEqual(records(native.split('\n')), expected);
console.log('Matched all four route readiness cases and two malformed packing routes.');
