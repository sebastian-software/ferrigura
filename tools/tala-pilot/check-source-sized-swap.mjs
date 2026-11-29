// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(checkout && (nativeTests || capture), 'Pass the pinned D2 checkout and native test executable.');
const prefix = 'TALA_SOURCE_SIZED_SWAP ';
const receipts = (lines) => lines.flatMap((line) => {
  const offset = line.indexOf(prefix);
  return offset < 0 ? [] : [line.slice(offset + prefix.length)];
});
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-move-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestSwapSearchAfterMoveMatchesFresh$',
  sourceHooks: {
    'optimizer_unoccupied_test.go': (code) => {
      const start = 'func TestSwapSearchAfterMoveMatchesFresh(t *testing.T) {';
      const end = '// TestScorerMatchesNodeEdgeLength pins';
      for (const anchor of [start, end]) assert.equal(code.split(anchor).length, 2);
      const [before, rest] = code.split(start);
      const [body, after] = rest.split(end);
      const anchors = [
        ['result := fmt.Sprintf("moved %v err %v", moved, err)', 'moveStatus, moveWork := sizedMoveStatus(err, "move"), guard.Used()\n\t\t\tswapStatus, didReuse := "skipped", false\n\t\t\tvar candidate *layoutgraph.Node\n\t\t\tresult := fmt.Sprintf("moved %v err %v", moved, err)'],
        ['reused++', 'reused++\n\t\t\t\t\tdidReuse = true'],
        ['\n\t\t\t\tvar candidate *layoutgraph.Node', ''],
        ['result += fmt.Sprintf(" swap', 'swapStatus = sizedMoveStatus(err, "swap")\n\t\t\t\tresult += fmt.Sprintf(" swap'],
        ['var positions []string', 'observeSizedSwap(t, trial, fast, optim, moved, moveStatus, moveWork, swapStatus, candidate, didReuse, guard.Used())\n\t\t\tvar positions []string'],
      ];
      let instrumented = body;
      for (const [anchor, replacement] of anchors) {
        assert.equal(instrumented.split(anchor).length, 2, anchor);
        instrumented = instrumented.replace(anchor, replacement);
      }
      return before + start + instrumented + end + after;
    },
  },
});
assert(source.some((line) => line.startsWith('--- PASS: TestSwapSearchAfterMoveMatchesFresh ')));
const expected = receipts(source);
assert.equal(expected.length, 1000);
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
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/sized-swap-receipts.jsonl',
  import.meta.url,
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(resolve(nativeTests), ['source_swap_search_after_move_matches_pinned_fresh', '--nocapture'], {
    encoding: 'utf8', env: { ...process.env, TALA_SOURCE_SWAP_TRACE: '1' }, timeout: 60_000, maxBuffer: 2_000_000,
  });
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(`${action} for 500 swap searches (${outcomes.reused} score reuses, ${outcomes.candidates} candidates, ${outcomes.errors} resource failures).`);
