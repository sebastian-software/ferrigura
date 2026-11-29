// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(checkout && (nativeTests || capture), 'Pass the pinned D2 checkout and native test executable.');
const prefix = 'TALA_SOURCE_NO_SEARCH_MOVE ';
const receipts = (lines) => lines.flatMap((line) => {
  const offset = line.indexOf(prefix);
  return offset < 0 ? [] : [line.slice(offset + prefix.length)];
});
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-move-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestMoveNodeToBestWithoutSearchMatchesStepped$',
  sourceHooks: {
    'move_stepped_test.go': (code) => {
      const start = 'func TestMoveNodeToBestWithoutSearchMatchesStepped(t *testing.T) {';
      const end = '// nilSearchMoveCase builds';
      for (const anchor of [start, end]) assert.equal(code.split(anchor).length, 2);
      const [before, rest] = code.split(start);
      const [body, after] = rest.split(end);
      const anchors = [
        ['if r := recover(); r != nil {', 'if r := recover(); r != nil {\n\t\t\t\t\t\tobserveNoSearchMove(t, trial, stepped, ctx.Done() != nil, optim, node, nodes, carrier, false, guard.Used(), nil, r)'],
        ['return fmt.Sprintf("moved %v err %v exact', 'observeNoSearchMove(t, trial, stepped, ctx.Done() != nil, optim, node, nodes, carrier, movedResult, guard.Used(), err, nil)\n\t\t\t\treturn fmt.Sprintf("moved %v err %v exact'],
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
assert(source.some((line) => line.startsWith('--- PASS: TestMoveNodeToBestWithoutSearchMatchesStepped ')));
const full = receipts(source);
assert.equal(full.length, 2400);
const unsupported = {};
const expected = full.filter((row, index) => {
  const { trial, stepped, done, nilChild, status } = JSON.parse(row);
  assert.equal(trial, Math.floor(index / 2) % 600);
  assert.equal(stepped, index % 2 === 1);
  assert.equal(done, index >= 1200);
  if (nilChild !== 0 || status.startsWith('panic: ')) {
    const reason = nilChild !== 0 ? 'nil child' : status;
    unsupported[reason] = (unsupported[reason] ?? 0) + 1;
    return false;
  }
  return true;
});
assert(expected.length > 0 && expected.length < full.length);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/sized_move/no-search-receipts.jsonl',
  import.meta.url,
);
if (capture) await writeFile(resolve(capture), full.join('\n') + '\n');
else assert.deepEqual(full, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(resolve(nativeTests), ['source_motion_without_search_matches_representable_pinned_cases', '--nocapture'], {
    encoding: 'utf8', env: { ...process.env, TALA_SOURCE_NO_SEARCH_TRACE: '1' }, timeout: 60_000, maxBuffer: 4_000_000,
  });
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected.filter((row) => !JSON.parse(row).stepped));
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(`${action} for ${expected.length / 2} representable no-search fixtures with both original Go results. Source-only rows ${JSON.stringify(unsupported)}.`);
