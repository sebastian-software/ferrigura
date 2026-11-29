// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-index-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^(TestFerriguraObserveOVGIndex.*|TestOVGPortDirectionFilter.*|TestOVGProximityIndexDoesNotChargeEliminatedComparisons|TestOVGPortIndexDoesNotChargeEliminatedComparisons|TestOVGIndexConstructionConsumesBudgetsAndCancels|TestPortIndexDoesNotDependOnMapOrder|TestMergePortsDoesNotDependOnMapOrder|TestOVGAlignedOwnersMatchesOrderedScan|TestOVGAlignedOwnerWorkIsBounded)$',
  sourceHooks: {
    'ovg_aligned_owners_test.go': (source) => {
      const loop = '\tfor x := -6; x <= 6; x++ {';
      const visit = 'aligned := index.alignedOwners(float64(x), float64(y))';
      const comparison = '\t\t\tif !slices.Equal(got, want) {';
      const end = '\n}\n\nfunc TestOVGAlignedOwnerWorkIsBounded';
      const limited = '_, _, err = aligned.next(guard)';
      for (const anchor of [loop, visit, comparison, end, limited])
        assert.equal(source.split(anchor).length, 2);
      return source
        .replace(loop, '\tbuild := guard.work\n\tdigest := uint64(14695981039346656037)\n' + loop)
        .replace(visit, 'before := guard.work\n\t\t\t' + visit)
        .replace(
          comparison,
          '\t\t\tobserveSourceAlignedOwners(&digest, got, guard.work-before)\n' + comparison
        )
        .replace(
          end,
          '\n\tfmt.Printf("TALA_OVG_ALIGNED_OWNERS queries %d %016x\\n", build, digest)' + end
        )
        .replace(limited, limited + '\n\t\t\tobserveSourceAlignedLimit(kind, guard, aligned)')
        .replace('import (', 'import (\n\t"fmt"');
    },
    'port_order_test.go': (source) => {
      const index = 'wantOwners, wantErr, wantWork = index.owners, limitErr.Error(), guard.work';
      const merge = 'want = points';
      assert.equal(source.split(index).length, 2);
      assert.equal(source.split(merge).length, 2);
      return source
        .replace(
          index,
          index +
            '\n\t\t\tobserveSourcePortOwnerOrder(t, seed, index, ports, guard, limited, limitErr)'
        )
        .replace(merge, merge + '\n\t\t\tobserveSourcePortMergeOrder(t, seed, points, guard)');
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  [
    'source_ovg_port_direction_filter',
    'source_ovg_sparse_',
    'source_ovg_index_construction',
    'source_ovg_aligned_owner',
    '--nocapture',
    '--test-threads=1',
  ],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');

const prefix = 'TALA_OVG_INDEX ';
const observations = (lines) =>
  lines
    .filter((line) => line.includes(prefix))
    .map((line) => line.slice(line.indexOf(prefix) + prefix.length))
    .sort();
const expected = observations(go);
assert.equal(expected.length, 12);
assert.deepEqual(observations(rust), expected);
console.log(
  `Matched ${expected.length} pinned Go OVG filter and index receipts. ${expected.join('; ')}`
);

const rows = (prefix) =>
  go.filter((line) => line.startsWith(prefix)).map((line) => JSON.parse(line.slice(prefix.length)));
const byOwner = rows('TALA_SOURCE_PORT_OWNER_ORDER ');
const merged = rows('TALA_SOURCE_PORT_MERGE_ORDER ');
const seeds = Array.from({ length: 20 }, (_, i) => i);
assert.deepEqual(
  byOwner.map(({ seed }) => seed),
  seeds
);
assert.deepEqual(
  merged.map(({ seed }) => seed),
  seeds
);
const portOrder = byOwner.map((row, i) => {
  const { seed, ...merge } = merged[i];
  assert.equal(seed, row.seed);
  assert.equal(row.limit, row.used - 7);
  assert(row.limitedUsed <= row.limit, row.limitError);
  return { ...row, merge };
});
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + portOrder.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/ovg/intersections/port-order.json',
    import.meta.url
  );
  assert.deepEqual(portOrder, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log(
  'Matched 20 pinned port owner and merge orders, work ceilings, and ordered visibility points.'
);

const alignedPrefix = 'TALA_OVG_ALIGNED_OWNERS ';
const aligned = (lines) =>
  lines
    .filter((line) => line.includes(alignedPrefix))
    .map((line) => line.slice(line.indexOf(alignedPrefix) + alignedPrefix.length))
    .sort();
const alignedExpected = aligned(go);
if (process.env.TALA_OVG_ALIGNED_RECEIPT) {
  await writeFile(resolve(process.env.TALA_OVG_ALIGNED_RECEIPT), JSON.stringify(alignedExpected));
}
assert.equal(alignedExpected.length, 4);
assert.deepEqual(aligned(rust), alignedExpected);
console.log(
  'Matched 169 source aligned-owner queries plus local, aggregate, and cancellation boundaries.'
);
