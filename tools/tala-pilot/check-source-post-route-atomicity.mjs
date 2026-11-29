// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_POST_ROUTE_ATOMICITY ';
function rows(lines) {
  return lines
    .flatMap((line) => {
      const index = line.indexOf(prefix);
      return index < 0 ? [] : [line.slice(index + prefix.length)];
    })
    .sort();
}
function addObservation(source, test, marker, observation) {
  const start = source.indexOf(`func ${test}(`);
  const end = source.indexOf('\nfunc ', start + 1);
  assert(start >= 0 && end > start);
  const method = source.slice(start, end);
  assert.equal(method.split(marker).length, 2);
  return source.slice(0, start) + method.replace(marker, marker + observation) + source.slice(end);
}
const expected = rows(
  await observeSourceTest(checkout, {
    observer: 'trace-source-post-route-atomicity-test.go.txt',
    packageName: 'routing',
    testPattern:
      '^Test(PostRouteStagesRestoreExactRoutesOnLateCancellation|PostRouteStagesEnforceInjectedWorkLimits|PostRouteStageWorkLimitsRollBackAfterMutation|RouteStagePreflightCapsExtraEdgesBeforeSnapshot|RouteStagePanicRestoresGraphCachesAndNodePositions|RouteWorkGuardAdditionCannotOverflow)$',
    sourceHooks: {
      'post_route_atomicity_test.go': (source) => {
        const before = 'type cancelWhenRouteMutates struct {';
        const polling = 'func (ctx *cancelWhenRouteMutates) Err() error {';
        assert.equal(source.split(before).length, 2);
        assert.equal(source.split(polling).length, 2);
        let body = source.replace(before, before + '\n\tpolls uint64');
        body = body.replace(polling, polling + '\n\tctx.polls++');
        body = addObservation(
          body,
          'TestPostRouteStagesRestoreExactRoutesOnLateCancellation',
          'snapshot.assertRestored(t)',
          '\n\t\t\tobservePostRouteAtomicity(t, "late-cancel", test.name, ctx.polls)'
        );
        body = addObservation(
          body,
          'TestPostRouteStagesEnforceInjectedWorkLimits',
          'err = test.run(graph, guard)',
          '\n\t\t\tobservePostRouteAtomicity(t, "hostile-work", test.name, guard.used)'
        );
        return addObservation(
          body,
          'TestPostRouteStageWorkLimitsRollBackAfterMutation',
          'snapshot.assertRestored(t)',
          '\n\t\t\t\t\tobservePostRouteAtomicity(t, "late-limit", test.name, limit)'
        );
      },
    },
  })
);
const output = execFileSync(
  resolve(native),
  ['post_route_tests::source_post_route', '--nocapture'],
  {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_POST_ROUTE_ATOMICITY: '1' },
  }
);
const actual = rows(output.split('\n'));
assert.equal(expected.length, 12);
assert.deepEqual(actual, expected);
console.log(
  `Matched ${actual.length} post-route cancellation and work boundaries against the original pinned Go tests.`
);
