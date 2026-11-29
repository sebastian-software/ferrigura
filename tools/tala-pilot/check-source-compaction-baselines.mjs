import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-compaction-baselines-test.go.txt',
  packageName: 'placement',
  testPattern: '^Test(MoveNodeToBestMatchesBaseline|ShiftSubgraphsMatchesBaseline)$',
  sourceHooks: {
    'moves_reuse_test.go': (source) => {
      const move = 'got := run(moveNodeToBest)';
      const shift = 'gotPositions, gotChanges := run(shiftSubgraphs)';
      assert.equal(source.split(move).length, 2);
      assert.equal(source.split(shift).length, 2);
      return source
        .replace(
          move,
          move +
            '\n\t\t\temitFerriguraMoveBaseline(seed, includeSizes, got.moved, got.x, got.y, got.units, got.err)'
        )
        .replace(
          shift,
          shift +
            '\n\t\t\t\temitFerriguraShiftBaseline(seed, isHorizontal, includeSizes, gotPositions, gotChanges)'
        );
    },
  },
});
for (const [kind, test, total] of [
  ['MOVE', 'original_compaction_move_retains_duplicate_candidate_work_and_outcomes', 400],
  ['SHIFT', 'original_compaction_group_shifts_preserve_order_and_fractional_positions', 480],
]) {
  const rust = execFileSync(resolve(tests), [test, '--nocapture'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 16_000_000,
  }).split('\n');
  const receipts = (lines) =>
    lines.filter((line) => line.startsWith(`FERRIGURA_COMPACTION_BASELINE_${kind} `));
  const expected = receipts(go);
  assert.equal(expected.length, total);
  const actual = receipts(rust);
  assert.equal(actual.length, expected.length);
  expected.forEach((line, trial) => assert.equal(actual[trial], line, `${kind} trial ${trial}`));
  console.log(`Matched all ${total} original compaction ${kind.toLowerCase()} cases.`);
}
