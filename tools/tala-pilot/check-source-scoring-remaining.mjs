// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(source, original, replacement) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, replacement);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-scoring-remaining-test.go.txt',
  packageName: 'placementcost',
  testPattern:
    '^Test(ScoringAncestryMatchesIsDescendantOf|NodeEdgeLengthCanceledDuringEdgeScan|ScoringEntryPointsObserveCanceledDoneContext)$',
  sourceHooks: {
    'edge_length_inline_test.go'(source) {
      return replace(
        source,
        'chain, ok := appendScoringAncestry(nil, n)',
        'chain, ok := appendScoringAncestry(nil, n)\n\t\t\tobserveScoringAncestry(trial, n, chain, nodes, ok)'
      );
    },
    'poll_test.go'(source) {
      return replace(
        source,
        'requireCanceledAt(t, run(), "EdgeLength")',
        'err := run()\n\t\t\trequireCanceledAt(t, err, "EdgeLength")\n\t\t\tobserveCanceledScoringEntry(name, err)'
      );
    },
    'test_helpers_test.go'(source) {
      source = replace(
        source,
        'type cancelAfterErrChecks struct {',
        'type cancelAfterErrChecks struct {\n\tchecks int'
      );
      return replace(
        source,
        'func (ctx *cancelAfterErrChecks) Err() error {',
        'func (ctx *cancelAfterErrChecks) Err() error {\n\tctx.checks++'
      );
    },
    'edge_length_runtime_test.go'(source) {
      const before = 'func TestNodeEdgeLengthCanceledDuringEdgeScan(t *testing.T) {';
      const after = '\nfunc newParallelLabeledEdgeLengthGraph';
      const [prefix, tests] = source.split(before);
      assert(tests, before);
      const [caseBody, rest] = tests.split(after);
      assert(rest, after);
      return (
        prefix +
        before +
        replace(
          caseBody,
          'requireCanceledAt(t, err, "EdgeLength")',
          'requireCanceledAt(t, err, "EdgeLength")\n\tobserveScoringCancellation(err, ctx.checks)'
        ) +
        after +
        rest
      );
    },
  },
});
const rust = [
  'source_scoring_ancestry_matches_native_descendant_lookup',
  'source_node_edge_length_cancels_when_the_incidence_scan_begins',
  'source_scoring_entry_points_reject_preexisting_signal_cancellation',
].flatMap((test) =>
  execFileSync(resolve(nativeTests), [test, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 4_000_000,
  }).split('\n')
);

function observations(lines, kind) {
  const prefix = `TALA_SOURCE_SCORING_${kind} `;
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

for (const [kind, count] of [
  ['ANCESTRY', 3600],
  ['CANCEL', 1],
  ['CANCELED_ENTRY', 9],
]) {
  const expected = observations(go, kind);
  const actual = observations(rust, kind);
  if (kind === 'CANCELED_ENTRY') {
    const byName = ([left], [right]) => left.localeCompare(right);
    expected.sort(byName);
    actual.sort(byName);
  }
  assert.equal(expected.length, count, kind);
  assert.equal(actual.length, count, kind);
  for (let index = 0; index < count; index++) {
    assert.deepEqual(actual[index], expected[index], `${kind} row ${index}`);
  }
}
console.log(
  'Matched 46,800 ancestry checks, the exact fourth poll of the edge scan, and all nine canceled scoring entries against pinned Go.'
);
