import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-slice-sort-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestSortSliceExactMatchesSortSlice$',
  sourceHooks: {
    'sort_exact_test.go': (source) => {
      const measured = '\t\tsortSliceExact(got, less)';
      assert.equal(source.split(measured).length, 2);
      return source.replace(
        measured,
        `${measured}
		order := make([]int, len(want))
		for i, item := range want {
			order[i] = item.id
		}
		emitFerriguraSliceSort(trial, order)`
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_slice_sort_preserves_every_tie_nan_and_signed_zero_permutation', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_SLICE_SORT '));
const expected = receipts(go);
assert.equal(expected.length, 2000);
const actual = receipts(rust);
assert.equal(actual.length, expected.length);
expected.forEach((line, trial) => assert.equal(actual[trial], line, `sort trial ${trial}`));
console.log('Matched all 2,000 original Go sort.Slice permutations.');
