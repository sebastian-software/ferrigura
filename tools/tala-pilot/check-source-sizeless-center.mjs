import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-sizeless-center-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestOptimize$',
  sourceHooks: {
    'sizeless_optimizer_test.go': (source) => {
      const start = 'func TestOptimize(t *testing.T) {';
      const end = 'func TestSizelessOptimizerRebuildsOccupancyAfterCancellation';
      const [before, rest] = source.split(start);
      assert(rest);
      const [original, after] = rest.split(end);
      assert(after);
      const stage = 'err = optim.optimize(ctx, 0)';
      assert.equal(original.split(stage).length, 3);
      let pass = 0;
      return (
        before +
        start +
        original.replaceAll(
          stage,
          () => stage + `\n\temitFerriguraSizelessCenter(${++pass}, n1, n2, n3, n4, n5)`
        ) +
        end +
        after
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_optimize_moves_only_the_unfixed_center_and_is_idempotent', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_SIZELESS_CENTER '));
const expected = receipts(go);
assert.equal(expected.length, 10);
assert.deepEqual(receipts(rust), expected);
console.log('Matched both original sizeless optimizer passes, including all fixed positions.');
