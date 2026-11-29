import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-pairwise-overlap-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestEvaluationOrderOverlapSetFromMapKeepsEveryPair$',
  sourceHooks: {
    'eval_order_test.go': (source) => {
      const measured = 'set := existingOverlapSetFromMap(pairs)';
      assert.equal(source.split(measured).length, 2);
      return source.replace(measured, measured + '\n\t\temitFerriguraOverlapRows(n, set)');
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_pairwise_overlap_import_preserves_every_directional_relation', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) =>
  lines.filter((line) => line.startsWith('FERRIGURA_OVERLAP_ROWS ')).sort();
const expected = receipts(go);
assert.equal(expected.length, 76);
assert.deepEqual(receipts(rust), expected);
console.log('Matched all 76 original directional overlap rows.');
