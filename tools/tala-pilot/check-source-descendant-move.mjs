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
const prefix = 'TALA_SOURCE_DESCENDANT_MOVE ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-move-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestCountedMoveWithDescendantsMatchesStepped$',
  sourceHooks: {
    'optimizer_search3_test.go': (code) => {
      const start = 'func TestCountedMoveWithDescendantsMatchesStepped(t *testing.T) {';
      assert.equal(code.split(start).length, 2);
      const [before, body] = code.split(start);
      const anchors = [
        [
          'return "no container", 0',
          'observeDescendantMove(t, trial, fast, all, g.Nodes, nil, "", nil, 0, false, false)\n\t\t\t\treturn "no container", 0',
        ],
        ['var err error', 'phase := "search"\n\t\t\tvar err error'],
        [
          'if err == nil {\n\t\t\t\tswitch {',
          'if err == nil {\n\t\t\t\tphase = "move"\n\t\t\t\tswitch {',
        ],
        [
          'return fmt.Sprintf("moved %v err %v exact',
          'observeDescendantMove(t, trial, fast, all, g.Nodes, node, phase, err, guard.Used(), movedResult, optim.moveExact)\n\t\t\treturn fmt.Sprintf("moved %v err %v exact',
        ],
      ];
      let instrumented = body;
      for (const [anchor, replacement] of anchors) {
        assert.equal(instrumented.split(anchor).length, 2, anchor);
        instrumented = instrumented.replace(anchor, replacement);
      }
      return before + start + instrumented;
    },
  },
});
assert(
  source.some((line) => line.startsWith('--- PASS: TestCountedMoveWithDescendantsMatchesStepped '))
);
const expected = receipts(source);
assert.equal(expected.length, 1000);
const kinds = { container: 0, cluster: 0, sequence: 0, 'no-carrier': 0 };
let moved = 0;
let failures = 0;
for (const [index, row] of expected.entries()) {
  const receipt = JSON.parse(row);
  assert.equal(receipt.trial, Math.floor(index / 2));
  assert.equal(receipt.counted, index % 2 === 0);
  if (receipt.counted) {
    kinds[receipt.kind || 'no-carrier']++;
    moved += Number(receipt.moved);
    failures += Number(receipt.status !== 'ok' && receipt.status !== 'no-carrier');
  }
}
assert(Object.values(kinds).every((count) => count > 0) && moved > 0 && failures > 0);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/sized_move/descendant-move-receipts.jsonl',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_counted_descendant_move_matches_pinned_stepped', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_DESCENDANT_MOVE_TRACE: '1' },
      timeout: 60_000,
      maxBuffer: 2_000_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  assert.deepEqual(receipts(native.split('\n')), expected);
}
const action = nativeTests ? 'Matched Go and Rust' : 'Observed pinned Go';
console.log(
  `${action} for 500 descendant move fixtures (${moved} moved, ${failures} errors; carrier inventory ${JSON.stringify(kinds)}).`
);
