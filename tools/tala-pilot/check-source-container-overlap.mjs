import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-container-overlap-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestContainerOverlapCheckMatchesGraphCheck$',
  sourceHooks: {
    'transaction_marks_test.go': (source) => {
      const measured = 'require.Equal(t, legacyGuard.Used(), runGuard.Used())';
      assert.equal(source.split(measured).length, 2);
      return source.replace(
        measured,
        measured +
          '\n\t\t\t\temitFerriguraContainerOverlap(seed, container, gotBad, runGuard.Used())'
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_container_overlap_checks_match_graph_checks_after_snapshot_replacement', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) =>
  lines.filter((line) => line.startsWith('FERRIGURA_CONTAINER_OVERLAP ')).sort();
const expected = receipts(go);
assert(expected.length > 0 && expected.some((line) => line.includes(' true ')));
const actual = receipts(rust);
assert.equal(actual.length, expected.length);
expected.forEach((line, index) => assert.equal(actual[index], line, `container ${index}`));
console.log(
  `Matched ${expected.length} original container overlap verdicts and work counts across 300 graphs.`
);
