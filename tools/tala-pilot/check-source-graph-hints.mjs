// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(source, original, replacement) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, replacement);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-graph-hints-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestSnapshotSlotsLookupIgnoresStaleHints$',
  sourceHooks: {
    'snapshot_slots_test.go'(source) {
      source = replace(source, 'for i, slots := range sets {',
        'for i, slots := range sets {\n\t\t\tobserved := make([]int, 0, len(nodes))');
      source = replace(source, 'if got := slots.slotOf(node); got != slot {',
        'got := slots.slotOf(node)\n\t\t\t\tobserved = append(observed, got)\n\t\t\t\tif got != slot {');
      return replace(source, 'if got := slots.slotOf(&copied); got != -1 {',
        'observeSourceSnapshotSlotTrial(trial, i, &copied, observed)\n\t\t\tif got := slots.slotOf(&copied); got != -1 {');
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['source_snapshot_slots_ignore_stale_hints_and_value_copies', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 1_000_000 },
).split('\n');

function observations(lines) {
  const prefix = 'TALA_SOURCE_GRAPH_HINTS ';
  return lines.filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = observations(go);
assert.equal(expected.length, 600);
assert.deepEqual(observations(rust), expected);
console.log('Matched all 600 snapshot slot sets and 38,400 ordered lookups against pinned Go.');
