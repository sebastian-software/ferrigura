import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-descendant-walk-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestDescendantWalkScratchMatchesReference$',
  sourceHooks: {
    'walk_scratch_test.go': (source) => {
      const measured = 'require.Equal(t, wantUnits, walkGuard.Used())';
      assert.equal(source.split(measured).length, 2);
      return source.replace(
        measured,
        measured + '\n\t\t\t\temitFerriguraDescendantWalk(seed, start, got, walkGuard.Used())'
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_descendant_walk_matches_the_original_dag_order_and_work', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_DESCENDANT_WALK '));
const expected = receipts(go);
assert.equal(expected.filter((line) => /^FERRIGURA_DESCENDANT_WALK \d+ 0 /.test(line)).length, 120);
const actual = receipts(rust);
assert.equal(actual.length, expected.length);
expected.forEach((line, index) => assert.equal(actual[index], line, `walk ${index}`));
console.log(
  `Matched ${expected.length} original descendant walks and work counts across 120 graphs.`
);
