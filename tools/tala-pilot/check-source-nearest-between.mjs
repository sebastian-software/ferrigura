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
const prefix = 'TALA_SOURCE_NEAREST_BETWEEN ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset === -1 ? [] : [line.slice(offset + prefix.length)];
  });

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-nearest-between-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestNearestBetweenConnectedMatchesOrderedList$',
  sourceHooks: {
    'gap_noop_replay_test.go': (code) => {
      const start = 'func TestNearestBetweenConnectedMatchesOrderedList';
      const queryLoop = 'for range 30 {';
      const want =
        'want := nearestBetween(layoutgraph.Nodes(ahead.ConnectedNodes(excluded, graph)), behind, ahead, inContainer, isHorizontal, forwards)';
      const comparison = 'if got != want {';
      assert.equal(code.split(start).length, 2);
      const [before, test] = code.split(start);
      for (const anchor of [queryLoop, want, comparison])
        assert.equal(test.split(anchor).length, 2);
      const withTrace = test
        .replace(queryLoop, 'witness := newNearestBetweenWitness(graph)\n\t\t' + queryLoop)
        .replace(
          want,
          'ordered := layoutgraph.Nodes(ahead.ConnectedNodes(excluded, graph))\n\t\t\t\t\t' +
            want.replace('layoutgraph.Nodes(ahead.ConnectedNodes(excluded, graph))', 'ordered')
        )
        .replace(
          comparison,
          'witness.record(ordered, behind, ahead, inContainer, excluded, isHorizontal, forwards, got)\n\t\t\t\t\t' +
            comparison
        );
      const finish = '\n\t}\n}';
      const offset = withTrace.lastIndexOf(finish);
      assert(offset >= 0);
      return (
        before +
        start +
        withTrace.slice(0, offset) +
        '\n\t\twitness.report(seed)' +
        withTrace.slice(offset)
      );
    },
  },
});
const expected = receipts(source);
assert.equal(expected.length, 40);
const totals = expected.reduce(
  ({ cases, hits, ties }, row) => {
    const match = /cases=(\d+) hits=(\d+) ties=(\d+)/u.exec(row);
    assert(match, row);
    return {
      cases: cases + Number(match[1]),
      hits: hits + Number(match[2]),
      ties: ties + Number(match[3]),
    };
  },
  { cases: 0, hits: 0, ties: 0 }
);
assert(totals.ties > 0);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/gap_normalization/geometry/nearest-receipts.txt',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_nearest_between_matches_all_pinned_ordered_reachability_cases', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_NEAREST_BETWEEN_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
console.log(
  `Matched ${totals.cases} original nearest queries, ${totals.hits} hits, and ${totals.ties} ties.`
);
