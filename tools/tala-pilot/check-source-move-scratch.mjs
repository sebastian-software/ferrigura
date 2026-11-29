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
const prefix = 'TALA_SOURCE_MOVE_SCRATCH ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-move-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestMoveScratchMatchesAllocatingHelpers$',
  sourceHooks: {
    'optimizer_search3_test.go'(code) {
      const start = 'func TestMoveScratchMatchesAllocatingHelpers(t *testing.T) {';
      const end = 'func nodeIDs(';
      for (const anchor of [start, end]) assert.equal(code.split(anchor).length, 2);
      const [before, rest] = code.split(start);
      let [body, after] = rest.split(end);
      const anchors = [
        [
          'var got, want string',
          '\nrow := startMoveScratchRow(trial, op, kind, allA)\nvar rowError error',
        ],
        [
          'd, err := scratch.descendantsInto(allA[i], guardA)',
          '\nrow.Descendants = append(row.Descendants, nodeIDs(d)...)\nrowError = err',
        ],
        [
          's, err := scratch.captureInto(nodesA, scratch.swapped, guardA)',
          '\nrow.recordSnapshots(s)\nrowError = err',
        ],
        [
          'm, err := scratch.candidateMovement(allA[i], guardA)',
          '\nrow.recordSnapshots(m.positions)\nrow.DescendantWork = m.descendantWork\nrowError = err',
        ],
        [
          'errA := scratch.moveAbs(allA[i], allA[i].TopLeft.X+dx, allA[i].TopLeft.Y+dy, guardA)',
          '\nrowError = errA',
        ],
        ['insideA = allPositions(allA)', '\nrow.Inside = moveScratchPositions(allA)'],
        ['got, want = fmt.Sprint(insideA, errA), fmt.Sprint(insideB, errB)', '\nrowError = errA'],
        ['operations++', '\nrow.recordWork(guardA.Used(), allA, rowError)'],
      ];
      for (const [anchor, suffix] of anchors) {
        assert.equal(body.split(anchor).length, 2, anchor);
        body = body.replace(anchor, anchor + suffix);
      }
      return before + start + body + end + after;
    },
  },
});
assert(
  source.some((line) => line.startsWith('--- PASS: TestMoveScratchMatchesAllocatingHelpers '))
);
const expected = receipts(source);
assert.equal(expected.length, 4787);

let digest = 0xcbf29ce484222325n;
let failures = 0;
let nilChildren = 0;
for (const encoded of expected) {
  const row = JSON.parse(encoded);
  assert(row.retained);
  failures += Number(!['ok', 'callback'].includes(row.status));
  nilChildren += Number(row.status === 'nil-descendant');
  for (const byte of Buffer.from(encoded + '\n')) {
    digest = BigInt.asUintN(64, (digest ^ BigInt(byte)) * 1099511628211n);
  }
}
const summary = `${expected.length} ${failures} ${nilChildren} ${digest.toString(16).padStart(16, '0')}`;
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/spatial_index/proof/tests/sized_move/no_search/move-scratch-receipts.txt',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), summary + '\n');
else assert.equal(summary, (await readFile(fixture, 'utf8')).trim());

if (nativeTests && nativeTests !== '-') {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_move_scratch_matches_allocating_helpers', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_MOVE_SCRATCH_TRACE: '1' },
      timeout: 60_000,
      maxBuffer: 16_000_000,
    }
  );
  const actual = receipts(native.split('\n'));
  assert.equal(actual.length, expected.length);
  for (const [i, row] of expected.entries()) {
    assert.equal(actual[i], row, `move scratch row ${i}`);
  }
}
console.log(`Move scratch receipts ${summary} (rows, failures, nil children, digest).`);
