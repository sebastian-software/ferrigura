// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the native test executable.');
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-score-table-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestScoreTableCache(Bounded|AfterPlacementsAndConcurrentUse)$',
  sourceHooks: {
    'optimizer_score_table_test.go': (code) => {
      const rounds = 'for range 5 {';
      const release = 'checkScoreTableCache(t, "after a release")';
      const placement = `if err := prepareForPlacement(ctx, g, seed); err == nil {
					_ = Place(ctx, g, seed)
				}`;
      for (const anchor of [rounds, release, placement]) assert.equal(code.split(anchor).length, 2);
      return code
        .replace(rounds, 'for round := range 5 {')
        .replace(
          release,
          'tables, slots := ' +
            release +
            '\n\t\t\tobserveScoreTableRetained(size, round, tables, slots)'
        )
        .replace(
          placement,
          `status, geometry := "prepare", ""
				if err := prepareForPlacement(ctx, g, seed); err == nil {
					status = "ok"
					if err := Place(ctx, g, seed); err != nil {
						status = "place"
					}
					geometry = placedGeometry(g)
				}
				observeScoreTablePlacement(seed, status, geometry)`
        );
    },
  },
});
const native = execFileSync(
  resolve(nativeTests),
  ['source_score_table_cache_', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 120_000 }
).split('\n');
const receipts = (lines, prefix) =>
  lines.flatMap((line) => {
    const at = line.indexOf(prefix);
    return at < 0 ? [] : [line.slice(at + prefix.length)];
  });
const sourceBounds = receipts(source, 'FERRIGURA_SCORE_TABLE_BOUNDS ');
assert.equal(sourceBounds.length, 50);
assert.deepEqual(receipts(native, 'FERRIGURA_SCORE_TABLE_BOUNDS '), sourceBounds);
const placements = (lines) =>
  receipts(lines, 'FERRIGURA_SCORE_TABLE_PLACEMENT ')
    .map((line) => JSON.parse(line))
    .sort((a, b) => a.seed - b.seed);
const sourcePlacements = placements(source);
assert.equal(sourcePlacements.length, 12);
assert.deepEqual(placements(native), sourcePlacements);
console.log(
  'Matched 50 original score-table release decisions and exact geometry of 12 concurrent placements.'
);
