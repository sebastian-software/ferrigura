import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-position-dedup-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestSnapshotNodePositionsDedup$',
  sourceHooks: {
    'sort_exact_test.go': (source) => {
      const measured = 'holds := snapshotHolds(got)';
      assert.equal(source.split(measured).length, 2);
      return source.replace(measured, measured + '\n\t\temitFerriguraPositionDedup(trial, got)');
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  [
    'source_position_snapshots_skip_missing_seeds_keep_first_order_and_restore_identity',
    '--nocapture',
  ],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_POSITION_DEDUP '));
const expected = receipts(go);
assert.equal(expected.length, 300);
assert.deepEqual(receipts(rust), expected);
console.log(
  'Matched all 300 original position snapshot cases, including missing seeds and repeated nodes.'
);
