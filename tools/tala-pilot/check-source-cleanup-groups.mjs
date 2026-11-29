// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-cleanup-groups-test.go.txt',
  packageName: 'grouping',
  testPattern: '^Test(PilotSourceCleanupGroups|SequenceCanBeRebuiltAfterCleanup)$',
});
const prefix = 'TALA_SOURCE_CLEANUP_GROUPS ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 3);
const actual = JSON.parse(execFileSync(resolve(rust), ['--source-cleanup-groups'], {
  input: JSON.stringify(cases.map(({ input }) => input)),
  encoding: 'utf8',
  timeout: 20_000,
}));
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(`Matched ${cases.length} source Cleanup layouts, including order, vessel retirement, and restored incidence.`);
