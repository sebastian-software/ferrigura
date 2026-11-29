// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(source, marker, replacement) {
  assert.equal(source.split(marker).length, 2, marker);
  return source.replace(marker, replacement);
}

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-compaction-cancellation-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestMoveNodeToBest(AuxiliaryScore|PreservesGuard)CancellationLocation$',
  sourceHooks: {
    'auxiliary_score_cancellation_test.go'(source) {
      const marker = 'requireCanceledAt(t, err, "EdgeLength")';
      return replace(
        source,
        marker,
        marker + '\n\t\t\tobserveSourceCompactionCancellation(tt.name, g, ctx, guard, err)'
      );
    },
    'moves_guard_test.go'(source) {
      const marker = 'requireCanceledAt(t, err, "CompactionMoves")';
      const start = source.indexOf('func TestMoveNodeToBestPreservesGuardCancellationLocation(');
      assert(start >= 0);
      const end = source.indexOf('\nfunc ', start + 1);
      assert(end > start);
      return (
        source.slice(0, start) +
        replace(
          source.slice(start, end),
          marker,
          marker +
            '\n\tobserveSourceCompactionCancellation("optimization work", graph, guardCtx, guard, err)'
        ) +
        source.slice(end)
      );
    },
    'test_helpers_test.go'(source) {
      const kind = 'type cancelAfterErrChecks struct {';
      const method = 'func (ctx *cancelAfterErrChecks) Err() error {';
      return replace(
        replace(source, kind, kind + '\n\tsourceBoundaryChecks int'),
        method,
        method + '\n\tctx.sourceBoundaryChecks++'
      );
    },
  },
});

function observations(lines) {
  const prefix = 'TALA_SOURCE_COMPACTION_CANCEL ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)))
    .sort((a, b) => a[0].localeCompare(b[0]));
}

const expected = observations(source);
assert.equal(expected.length, 3);
const rust = execFileSync(
  resolve(nativeTests),
  ['source_move_keeps', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
assert.deepEqual(observations(rust), expected);
console.log('Matched both auxiliary scoring sites and the compaction guard against pinned Go.');
