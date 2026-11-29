// Compare source BalanceSymmetry geometry, work accounting and rollback.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-balance-symmetry-test.go.txt',
  packageName: 'placement',
  testPattern: '^Test(PilotSourceBalanceSymmetry|BalanceSymmetry.*)$',
});
const prefix = 'TALA_SOURCE_BALANCE_SYMMETRY ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 37);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-balance-symmetry'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
  })
);
for (const [index, expected] of cases.entries()) {
  assert.deepEqual(actual[index], expected.expected, expected.name);
}
console.log(
  `Matched ${cases.length} source BalanceSymmetry geometry, work, and cancellation outcomes.`
);
