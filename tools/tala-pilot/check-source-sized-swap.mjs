// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const args = process.argv.slice(2);
const withDone = args[0] === '--with-done';
const [checkout, nativeTests, capture] = withDone ? args.slice(1) : args;
const original = withDone
  ? 'TestCountedMoveAndSwapMatchSteppedWithDone'
  : 'TestSwapSearchAfterMoveMatchesFresh';
assert(
  checkout && (nativeTests || capture),
  'Pass the pinned D2 checkout and native test executable.'
);
const prefix = 'TALA_SOURCE_SIZED_SWAP ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-move-test.go.txt',
  packageName: 'placement',
  testPattern: `^${original}$`,
  sourceHooks: {
    [withDone ? 'optimizer_search3_test.go' : 'optimizer_unoccupied_test.go']: (code) => {
      const start = `func ${original}(t *testing.T) {`;
      const end = withDone
        ? '// TestCountedMoveRecordsFullScores checks'
        : '// TestScorerMatchesNodeEdgeLength pins';
      for (const anchor of [start, end]) assert.equal(code.split(anchor).length, 2);
      const [before, rest] = code.split(start);
      const [body, after] = rest.split(end);
      const moved = withDone ? 'movedResult' : 'moved';
      const movePhase = withDone ? 'phase' : '"move"';
      const result = `result := fmt.Sprintf("moved %v err %v", ${moved}, err)`;
      const anchors = [
        [
          result,
          `moveStatus, moveWork := sizedMoveStatus(err, ${movePhase}), guard.Used()\n\t\t\tswapStatus, didReuse := "skipped", false\n\t\t\tvar candidate *layoutgraph.Node\n\t\t\t${result}`,
        ],
        ['reused++', 'reused++\n\t\t\t\t\tdidReuse = true'],
        ['\n\t\t\t\tvar candidate *layoutgraph.Node', ''],
        [
          'result += fmt.Sprintf(" swap',
          'swapStatus = sizedMoveStatus(err, "swap")\n\t\t\t\tresult += fmt.Sprintf(" swap',
        ],
        [
          'var positions []string',
          `observeSizedSwap(t, trial, fast, optim, ${moved}, moveStatus, moveWork, swapStatus, candidate, didReuse, guard.Used())\n\t\t\tvar positions []string`,
        ],
      ];
      if (withDone) {
        anchors.unshift(
          ['var err error', 'phase := "search"\n\t\t\tvar err error'],
          [
            'if err == nil {\n\t\t\t\tswitch {',
            'if err == nil {\n\t\t\t\tphase = "move"\n\t\t\t\tswitch {',
          ]
        );
      }
      let instrumented = body;
      for (const [anchor, replacement] of anchors) {
        assert.equal(instrumented.split(anchor).length, 2, anchor);
        instrumented = instrumented.replace(anchor, replacement);
      }
      return before + start + instrumented + end + after;
    },
  },
});
assert(source.some((line) => line.startsWith(`--- PASS: ${original} `)));
const expected = receipts(source);
assert.equal(expected.length, withDone ? 2400 : 1000);
const outcomes = { reused: 0, candidates: 0, errors: 0 };
for (const [index, row] of expected.entries()) {
  const { trial, fast, moveStatus, swapStatus, reused, candidate } = JSON.parse(row);
  assert.equal(trial, Math.floor(index / 2));
  assert.equal(fast, index % 2 === 0);
  if (fast) {
    outcomes.reused += Number(reused);
    outcomes.candidates += Number(candidate !== 0);
    outcomes.errors += Number(moveStatus.endsWith('-budget') || swapStatus.endsWith('-budget'));
  }
}
const fixture = new URL(
  `../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/${withDone ? 'sized_move/with-done-receipts.jsonl' : 'sized-swap-receipts.jsonl'}`,
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const name = withDone
    ? 'source_counted_move_and_swap_with_signal_match_pinned_stepped'
    : 'source_swap_search_after_move_matches_pinned_fresh';
  const native = execFileSync(resolve(nativeTests), [name, '--nocapture'], {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_SWAP_TRACE: '1' },
    timeout: 60_000,
    maxBuffer: 4_000_000,
  });
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(
  `${action} for ${expected.length / 2} move-plus-swap fixtures (${outcomes.reused} score reuses, ${outcomes.candidates} candidates, ${outcomes.errors} resource failures).`
);
