// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

function observeAfter(source, name, marker, observation) {
  const start = source.indexOf(`func ${name}(`);
  assert(start >= 0, name);
  const next = source.indexOf('\nfunc ', start + 1);
  const end = next < 0 ? source.length : next;
  const method = source.slice(start, end);
  assert.equal(method.split(marker).length, 2, marker);
  const observed = method.replace(marker, `${marker}\n${observation}`);
  return source.slice(0, start) + observed + source.slice(end);
}

const regression = 'TestExistingOverlapRegressionCheckMatchesLegacyLoop';
const ordering = 'TestExistingOverlapRegressionStepsDoNotDependOnMapOrder';
const go = await observeSourceTest(checkout, {
  observer: 'trace-source-transaction-semantics-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: `^(${regression}|${ordering})$`,
  sourceHooks: {
    'existing_overlaps_test.go': (source) =>
      observeAfter(
        source,
        regression,
        'require.Equal(t, legacyErr, fastErr)',
        '\t\t\t\tobserveTransactionSemantics(fmt.Sprintf("regression %d %t", seed, dirty), []any{fastErr != nil, legacyErr != nil, fastUnits, legacyUnits})'
      ),
    'budget_order_test.go': (source) =>
      observeAfter(
        source,
        ordering,
        'require.Equal(t, used[0], used[1], "run %d: the batched and the stepped check", run)',
        '\t\tobserveTransactionSemantics(fmt.Sprintf("commit regression %d", run), used)'
      ),
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['commit::overlap_regression_tests', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');

function observations(lines) {
  const prefix = 'TALA_TX_SEMANTICS ';
  const result = new Map();
  for (const line of lines) {
    const start = line.indexOf(prefix);
    if (start < 0) continue;
    const [name, outcome] = JSON.parse(line.slice(start + prefix.length));
    assert(!result.has(name), name);
    result.set(name, outcome);
  }
  return result;
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.size, 612);
assert.equal(actual.size, expected.size);
for (const [name, outcome] of expected) {
  assert.deepEqual(actual.get(name), outcome, name);
}
console.log(`Matched ${expected.size} pinned Go overlap regression verdict and work receipts.`);
