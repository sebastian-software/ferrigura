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
const prefix = 'TALA_SOURCE_SIZED_MOVE ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-move-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestMoveNodeToBestMatchesStepped$',
  sourceHooks: {
    'optimizer_unoccupied_test.go': (code) => {
      const start = 'func TestMoveNodeToBestMatchesStepped(t *testing.T) {';
      const end = '// TestFillPlacementPointsLargeNodesMatchesLegacy drives';
      for (const anchor of [start, end]) assert.equal(code.split(anchor).length, 2);
      const [before, rest] = code.split(start);
      const [body, after] = rest.split(end);
      const anchors = [
        [
          'var movedResult bool',
          'phase := "search"\n\t\t\tsearchDistance, searchStatus := 0, "skipped"\n\t\t\tvar distance float64\n\t\t\tvar movedResult bool',
        ],
        [
          '_, err = optim.findClosestUnoccupiedDistanceGuarded',
          'distance, err = optim.findClosestUnoccupiedDistanceGuarded',
        ],
        [
          '_, err = optim.findClosestUnoccupiedDistanceStepped',
          'distance, err = optim.findClosestUnoccupiedDistanceStepped',
        ],
        [
          'if err == nil {\n\t\t\t\tswitch {',
          'if afterSearch {\n\t\t\t\tsearchDistance, searchStatus = int(distance), sizedMoveStatus(err, phase)\n\t\t\t}\n\t\t\tsearchWork := guard.Used()\n\t\t\tif err == nil {\n\t\t\t\tphase = "move"\n\t\t\t\tswitch {',
        ],
        [
          'var positions []string',
          'observeSizedMove(t, trial, counted, optim, node, searchWork, guard.Used(), searchDistance, searchStatus, movedResult, phase, err)\n\t\t\tvar positions []string',
        ],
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
assert(source.some((line) => line.startsWith('--- PASS: TestMoveNodeToBestMatchesStepped ')));
const expected = receipts(source);
assert.equal(expected.length, 1200);
for (const [index, row] of expected.entries()) {
  const { trial, counted } = JSON.parse(row);
  assert.equal(trial, Math.floor(index / 2));
  assert.equal(counted, index % 2 === 0);
}
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/sized-move-receipts.jsonl',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_move_node_to_best_matches_pinned_stepped', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_MOVE_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
const outcomes = { moved: 0, stayed: 0, errors: 0 };
for (const row of expected.filter((_, index) => index % 2 === 0)) {
  const { status, moved } = JSON.parse(row);
  outcomes[status !== 'ok' ? 'errors' : moved ? 'moved' : 'stayed']++;
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(
  `${action} for 600 original move fixtures (${outcomes.moved} moved, ${outcomes.stayed} stayed, ${outcomes.errors} errors) in both counted and stepped branches.`
);
