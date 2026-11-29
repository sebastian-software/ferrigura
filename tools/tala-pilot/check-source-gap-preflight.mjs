import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-gap-preflight-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestNormalizeGapsPreservesContextAndGraphPreflightOrder$',
  sourceHooks: {
    'gap_normalization_atomicity_test.go': (source) => {
      const empty = 'changed, err := NormalizeGaps(context.Background(), layoutgraph.NewGraph())';
      const cancelled = '_, err := NormalizeGaps(ctx, nil)';
      assert.equal(source.split(empty).length, 2);
      assert.equal(source.split(cancelled).length, 2);
      return source
        .replace(empty, empty + '\n\t\temitFerriguraGapPreflight("empty", changed)')
        .replace(
          cancelled,
          cancelled +
            '\n\t\temitFerriguraGapPreflight("cancelled", errors.Is(err, context.Canceled))'
        );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  [
    'source_gap_preflight_handles_empty_graphs_and_checks_cancellation_before_graph_access',
    '--nocapture',
  ],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_GAP_PREFLIGHT '));
const expected = receipts(go);
assert.equal(expected.length, 2);
assert.deepEqual(receipts(rust), expected);
console.log(
  'Matched empty and cancelled gap preflights. The source ledger verifies both required arguments.'
);
