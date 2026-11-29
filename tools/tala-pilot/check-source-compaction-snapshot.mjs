import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-compaction-snapshot-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestCompactionSubgraphSnapshotCancellationRestoresExactState$',
  sourceHooks: {
    'atomicity_test.go': (source) => {
      const attempt = 'ctx.costsChanged = ctx.graph.RoutingCosts() != ctx.originalCosts';
      const restored = 'if costs := g.RoutingCosts(); costs != originalCosts {';
      assert.equal(source.split(attempt).length, 2);
      assert.equal(source.split(restored).length, 2);
      return source
        .replace(
          attempt,
          attempt +
            '\n\t\t\temitFerriguraCompactionSnapshot("attempt", ctx.node, ctx.graph.RoutingCosts())'
        )
        .replace(
          restored,
          'emitFerriguraCompactionSnapshot("restored", moving, g.RoutingCosts())\n\t' + restored
        );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_compaction_subgraph_snapshot_cancellation_restores_positions_and_costs', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) =>
  lines.filter((line) => line.startsWith('FERRIGURA_COMPACTION_SNAPSHOT '));
const expected = receipts(go);
assert.equal(expected.length, 2);
assert.deepEqual(receipts(rust), expected);
console.log(
  'Matched the original post-inflation cancellation and exact restored compaction state.'
);
