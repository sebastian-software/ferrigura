import assert from 'node:assert/strict';
import { isDeepStrictEqual } from 'node:util';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const sourceHooks = {
  'sized_optimizer.go': (source) => {
    const boundary = 'if optim == nil || optim.g == nil {';
    assert.equal(source.split(boundary).length, 2);
    return source.replace(
      boundary,
      `defer pilotObserveSizedPassWork(ctx, guard, txGuard)\n\t${boundary}`
    );
  },
};
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-optimizer-test.go.txt',
  packageName: 'placement',
  testPattern: '^(TestPilotSourceSizedMemoMatrix|TestScoreMemoOptimizeCallsMatchWithout)$',
  sourceHooks,
});
const prefix = 'TALA_SOURCE_SIZED_MATRIX ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 80);
let passMatches = 0;
let geometryMatches = 0;
let memoMatches = 0;
for (const { trial, input, expected } of cases) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-sized-memo-matrix'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
      stdio: ['pipe', 'pipe', 'pipe'],
    })
  );
  for (let mode = 0; mode < 2; mode++) {
    let firstDifference;
    for (let i = 0; i < actual[mode].passes.length; i++) {
      const got = actual[mode].passes[i];
      const want = expected[mode].passes[i];
      if (isDeepStrictEqual(got, want)) passMatches++;
      if (
        isDeepStrictEqual(got.points, want.points) &&
        got.nextRandom === want.nextRandom &&
        got.status === want.status
      )
        geometryMatches++;
      const keys = Object.keys(want).filter((key) => !isDeepStrictEqual(want[key], got[key]));
      if (keys.length && !firstDifference) firstDifference = { pass: i, keys, got, want };
    }
    const memoMatched = isDeepStrictEqual(actual[mode].memoActivity, expected[mode].memoActivity);
    if (memoMatched) memoMatches++;
    if (firstDifference || !memoMatched) {
      console.log(
        JSON.stringify({
          trial,
          mode,
          firstDifference,
          actualActivity: actual[mode].memoActivity,
          expectedActivity: expected[mode].memoActivity,
        })
      );
    }
  }
}
console.log(
  `Matched ${passMatches}/1440 guarded sized passes, ${geometryMatches}/1440 point and seed outcomes, and ${memoMatches}/160 memo receipts.`
);
assert.equal(passMatches, 1440);
assert.equal(memoMatches, 160);
