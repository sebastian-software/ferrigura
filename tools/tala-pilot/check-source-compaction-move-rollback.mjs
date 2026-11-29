import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-compaction-move-rollback-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestCompactionMoveCancellationAndPanicRestoreExactState$',
  sourceHooks: {
    'moves_guard_test.go': (source) => {
      const trigger = 'ctx.observed = true\n\t\t\tif ctx.panic {';
      const restored =
        'if parent.TopLeft != positions[parent].pointer || child.TopLeft != positions[child].pointer {';
      const start = 'func TestCompactionMoveCancellationAndPanicRestoreExactState(t *testing.T) {';
      assert.equal(source.split(start).length, 2);
      const [prefix, test] = source.split(start);
      assert.equal(prefix.split(trigger).length, 2);
      assert.equal(test.split(restored).length, 2);
      return (
        prefix.replace(
          trigger,
          'ctx.observed = true\n\t\t\temitFerriguraCompactionMoveRollback(ctx.panic, "trial", ctx.graph)\n\t\t\tif ctx.panic {'
        ) +
        start +
        test.replace(
          restored,
          'emitFerriguraCompactionMoveRollback(test.panic, "restored", graph)\n\t\t\t' + restored
        )
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  [
    'original_compaction_move_cancel_and_unwind_restore_all_positions_and_cost_cache',
    '--nocapture',
  ],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) =>
  lines.filter((line) => line.startsWith('FERRIGURA_COMPACTION_MOVE ')).sort();
const expected = receipts(go);
assert.equal(expected.length, 16);
assert.deepEqual(receipts(rust), expected);
console.log(
  'Matched the original live trial movement and exact rollback on cancellation and unwind.'
);
