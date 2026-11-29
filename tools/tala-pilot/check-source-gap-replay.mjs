import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-gap-replay-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestGapNormalizationNoopReplayMatchesBaseline$',
  sourceHooks: {
    'gap_noop_replay_test.go': (source) => {
      const measured = 'baseline := run(normalizeGapsBaseline)';
      assert.equal(source.split(measured).length, 2);
      return source.replace(
        measured,
        measured +
          '\n\t\t\temitFerriguraGapReplay(withContainer, seed, baseline.changed, baseline.units, baseline.graph)'
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_gap_replay_matches_the_original_baseline_geometries_and_work', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_GAP_REPLAY '));
const expected = receipts(go);
assert.equal(expected.length, 16);
const actual = receipts(rust);
assert.equal(actual.length, expected.length);
expected.forEach((line, index) => assert.equal(actual[index], line, `gap replay ${index}`));
console.log('Matched 16 original gap normalization cases with exact geometry, verdict and work.');
