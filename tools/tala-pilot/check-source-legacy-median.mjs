// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(
  checkout && (nativeTests || capture),
  'Pass the pinned D2 checkout and the native test executable.'
);
const prefix = 'TALA_SOURCE_LEGACY_MEDIAN ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-legacy-median-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestOptimizerMedianMatchesLegacy$',
  sourceHooks: {
    'optimizer_unoccupied_test.go': (code) => {
      const anchor = 'for trial := 0; trial < 20000; trial++ {';
      const result = 'x, y, err := optimizerMedian(nodes, includeSizes, guard)';
      for (const expected of [anchor, result]) assert.equal(code.split(expected).length, 2);
      return code.replace(anchor, 'witness := newLegacyMedianWitness()\n\t' + anchor).replace(
        result,
        result +
          `
        witness.record(trial, pool, nodes, includeSizes, limit, guard.Used(), x, y, err)
        if (trial + 1) % 1000 == 0 {
          witness.report(trial / 1000)
          witness = newLegacyMedianWitness()
        }
        `
      );
    },
  },
});
const expected = receipts(source);
assert.equal(expected.length, 20);
assert(
  expected.every((row) =>
    /^\d+ rows=1000 limited=\d+ missing=\d+ nan=\d+ digest=[0-9a-f]{16}$/.test(row)
  )
);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/neighbors/median-receipts.txt',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_optimizer_median_matches_pinned_legacy_bits_and_work', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_LEGACY_MEDIAN_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
console.log('Matched all 20,000 original optimizer median fixtures.');
