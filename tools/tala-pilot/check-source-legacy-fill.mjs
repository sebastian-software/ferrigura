// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(
  checkout && (nativeTests || capture),
  'Pass the pinned D2 checkout and native test executable.'
);
const prefix = 'TALA_SOURCE_LEGACY_FILL ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-legacy-fill-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestFillPlacementPointsMatchesLegacy$',
  sourceHooks: {
    'optimizer_work_test.go': (code) => {
      const start = 'func TestFillPlacementPointsMatchesLegacy(t *testing.T) {';
      const end = 'func TestOptimizerDoesOverlapMatchesStepped(t *testing.T) {';
      const trial = 'for trial := 0; trial < 300; trial++ {';
      const calls = 'for call := 0; call < 4; call++ {';
      const result =
        'fastPoints, fastErr := optim.fillPlacementPointsGuarded(node, median, minUnocc, minimizingSelf, &fastScratch, fastGuard)';
      const finish = '\n\t}\n}\n';
      for (const anchor of [start, end]) assert.equal(code.split(anchor).length, 2);
      const [before, rest] = code.split(start);
      const [body, after] = rest.split(end);
      for (const anchor of [trial, calls, result, finish])
        assert.equal(body.split(anchor).length, 2);
      return (
        before +
        start +
        body
          .replace(trial, trial + '\n\t\twitness := newLegacyFillWitness()')
          .replace(calls, 'witness.start(trial, optim, node, limit)\n\t\t' + calls)
          .replace(
            result,
            result +
              '\n\t\t\twitness.record(call, median, minUnocc, minimizingSelf, fastPoints, &fastScratch, fastGuard.Used(), fastErr)'
          )
          .replace(finish, '\n\t\twitness.report(trial)' + finish) +
        end +
        after
      );
    },
  },
});
assert(source.some((line) => line.startsWith('--- PASS: TestFillPlacementPointsMatchesLegacy ')));
const expected = receipts(source);
assert.equal(expected.length, 300);
const totals = { calls: 0, limited: 0, points: 0 };
for (const [trial, row] of expected.entries()) {
  const match = /^(\d+) calls=(\d+) limited=(\d+) points=(\d+) digest=[0-9a-f]{16}$/.exec(row);
  assert(match, row);
  assert.equal(Number(match[1]), trial);
  totals.calls += Number(match[2]);
  totals.limited += Number(match[3]);
  totals.points += Number(match[4]);
}
assert(totals.calls > totals.limited && totals.limited > 0 && totals.points > 0);

const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/legacy-fill-receipts.txt',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_fill_placement_points_matches_pinned_legacy_order_and_work', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_LEGACY_FILL_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
console.log(
  `Matched 300 original placement graphs, ${totals.calls} calls (${totals.limited} limit refusals), and ${totals.points} ordered candidate points.`
);
