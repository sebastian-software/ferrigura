import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-optimizer-overlap-work-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestOptimizerDoesOverlapMatchesStepped$',
  sourceHooks: {
    'optimizer_work_test.go': (source) => {
      const measured =
        'stepped, steppedErr := optimizerDoesOverlapStepped(node, point, exceptions, steppedGuard)';
      assert.equal(source.split(measured).length, 2);
      return source.replace(
        measured,
        measured +
          '\n\t\temitFerriguraOptimizerOverlap(trial, node, limit, fast, fastErr, fastGuard.Used())'
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_optimizer_overlap_matches_stepped_at_every_original_limit', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_OPTIMIZER_OVERLAP '));
const expected = receipts(go);
assert.equal(expected.length, 500);
const actual = receipts(rust);
assert.equal(actual.length, expected.length);
expected.forEach((line, trial) => assert.equal(actual[trial], line, `overlap trial ${trial}`));
console.log('Matched all 500 original optimizer overlap scans, work limits and work receipts.');
