// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-edge-length-memo-test.go.txt',
  packageName: 'placementcost',
  testPattern: '^TestEdgeLength(SymmetryMemoMatchesUnmemoized|SharedEvaluationMatchesInline)$',
  sourceHooks: {
    'edge_length_fanout_test.go'(text) {
      const comparison = 'if math.Float64bits(memoized) != math.Float64bits(unmemoized) {';
      assert.equal(text.split(comparison).length, 2);
      const emit = 'observeSourceEdgeLengthMemo(g, abd, procs, unmemoized, memoized)';
      const sharedStart = text.indexOf('func TestEdgeLengthSharedEvaluationMatchesInline(');
      const sharedEnd = text.indexOf('\nfunc ', sharedStart + 1);
      assert(sharedStart >= 0 && sharedEnd > sharedStart);
      const sharedComparison = 'if math.Float64bits(shared) != math.Float64bits(inline) {';
      const shared = text
        .slice(sharedStart, sharedEnd)
        .replace(
          'for _, options := range []EdgeLengthOptions{',
          'for mode, options := range []EdgeLengthOptions{'
        )
        .replace('for range 20 {', 'for trial := range 20 {');
      assert.equal(shared.split(sharedComparison).length, 2);
      return (
        text.slice(0, sharedStart) +
        shared.replace(
          sharedComparison,
          'observeSourceEdgeLengthShared(mode, trial, inline, shared)\n\t\t\t' + sharedComparison
        ) +
        text.slice(sharedEnd).replace(comparison, emit + '\n\t\t\t\t' + comparison)
      );
    },
  },
});

function observations(lines, kind) {
  const prefix = `TALA_SOURCE_EDGE_LENGTH_${kind} `;
  return lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
}

const rust = execFileSync(
  resolve(nativeTests),
  ['scoring::remaining_tests::memo::source_edge_length_', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
const memo = observations(source, 'MEMO');
assert.equal(memo.length, 8);
assert.equal(memo.filter(([, , , , helpers]) => helpers === 3).length, 2);
assert.deepEqual(observations(rust, 'MEMO'), memo);
const shared = observations(source, 'SHARED');
assert.equal(shared.length, 60);
assert.deepEqual(observations(rust, 'SHARED'), shared);
console.log(
  `Matched ${memo.length} memo evaluations and ${shared.length} shared scoring rounds with pinned Go.`
);
