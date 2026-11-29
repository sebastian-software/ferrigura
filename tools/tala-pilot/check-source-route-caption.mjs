import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const prefix = 'FERRIGURA_ROUTE_CAPTION ';
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-route-caption-test.go.txt',
  packageName: 'routing',
  testPattern: '^Test(FerriguraSourceRouteCaption|FilterEdgeAncestorsOwnsRoutingObstaclePolicy)$',
  sourceHooks: {
    'filter_test.go': (source) => {
      const next = '\n}\n\n// filterEdgeAncestors is the unguarded reference';
      assert.equal(source.split(next).length, 2);
      return source.replace(next, '\n\tobserveSourceCaptionAncestorFilter(got, guard, limited)' + next);
    },
  },
});
const cases = observed.filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 61);
const actual = JSON.parse(execFileSync(resolve(native), ['--source-route-caption'], {
  encoding: 'utf8', timeout: 60_000, input: JSON.stringify(cases.map(({ input }) => input)),
}));
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(`Matched ${cases.length} pinned route caption boxes, cost bits, work and cancellation outcomes.`);

assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_CAPTION_ANCESTORS ')),
  ['TALA_SOURCE_CAPTION_ANCESTORS nodes=[2 3 4] full=4 limited=3'],
);
