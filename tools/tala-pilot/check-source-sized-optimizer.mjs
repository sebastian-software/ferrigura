import assert from 'node:assert/strict';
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
  testPattern:
    '^(TestPilotSourceSizedOptimizerPass|TestSizedOptimizerLowLimitRestoresExactState|TestSizedOptimizerMidMutationPanicRestoresExactState|TestOptimizerSuccessfulRunsRemainDeterministic|TestScoreMemoTableMatchesMap)$',
  sourceHooks,
});
const mismatch = [];
const memoActivity = [0, 0, 0];
const prefix = 'TALA_SOURCE_SIZED_PASS ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 13);
for (const { name, input, expected } of cases) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-sized-optimizer'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
      stdio: ['pipe', 'pipe', 'pipe'],
    })
  );
  for (const [index, amount] of actual.memoActivity.entries()) memoActivity[index] += amount;
  try {
    assert.deepEqual(actual, expected, name);
  } catch (error) {
    mismatch.push({ name, input, actual, expected });
  }
}
if (mismatch.length) console.error(JSON.stringify(mismatch));
assert.equal(mismatch.length, 0, 'All full sized passes must match');
console.log(
  `Matched ${cases.length} scenario groups of actual sized passes, guarded rollback, and Go random draws.`
);
assert(memoActivity[1] > 0 && memoActivity[2] > 0, 'Exercise full and lower-bound score reuse.');
console.log(
  `Observed ${memoActivity[1]} score memo hits, including ${memoActivity[2]} reusable bounds.`
);
