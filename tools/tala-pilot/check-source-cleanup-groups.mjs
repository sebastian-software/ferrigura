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
  testPattern:
    '^Test(PilotSourceCleanupGroups|PilotSourceSequenceDefiningEdges|SequenceCanBeRebuiltAfterCleanup)$',
});

function compare(prefix, command) {
  const cases = observed
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(cases.length, 3);
  const actual = JSON.parse(
    execFileSync(resolve(rust), [command], {
      input: JSON.stringify(cases.map(({ input }) => input)),
      encoding: 'utf8',
      timeout: 20_000,
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
}

compare('TALA_SOURCE_CLEANUP_GROUPS ', '--source-cleanup-groups');
compare('TALA_SOURCE_SEQUENCE_DEFINING ', '--source-sequence-defining-edges');
console.log('Matched 3 source Cleanup layouts and 3 sequence transition inventories.');
