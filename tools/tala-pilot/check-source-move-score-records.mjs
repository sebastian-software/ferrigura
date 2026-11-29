// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-move-score-records-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestCountedMoveRecordsFullScores$',
  sourceHooks: {
    'optimizer_search3_test.go'(source) {
      const marker = 'if err != nil || moved || !optim.current.matches(node) {';
      assert.equal(source.split(marker).length, 2);
      return source.replace(
        marker,
        'observeSourceMoveScoreRecord(ctx, trial, optim, node, moved, err)\n\t\t\t' + marker
      );
    },
  },
});
function observations(lines) {
  const prefix = 'TALA_SOURCE_MOVE_SCORE_RECORD ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}
const expected = observations(source);
assert.equal(expected.length, 1600);
const rust = execFileSync(
  resolve(nativeTests),
  ['source_counted_move_records_full_edge_length_and_auxiliary_scores', '--nocapture'],
  {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 4_000_000,
    env: { ...process.env, TALA_SOURCE_MOVE_SCORE_TRACE: '1' },
  }
).split('\n');
const actual = observations(rust);
assert.equal(actual.length, expected.length);
for (let index = 0; index < expected.length; index++) {
  assert.deepEqual(actual[index], expected[index], `optimizer recorded score ${index}`);
}
let fingerprint = 0xcbf2_9ce4_8422_2325n;
for (const row of expected) {
  for (const byte of Buffer.from(`${JSON.stringify(row)}\n`)) {
    fingerprint = BigInt.asUintN(64, (fingerprint ^ BigInt(byte)) * 0x0100_0000_01b3n);
  }
}
const checked = expected.filter(([, , , level]) => level > 0).length;
const checkedAll = expected.filter(([, , , level]) => level === 2).length;
assert.equal(checked, 1066);
assert.equal(checkedAll, 1066);
console.log(
  `Matched ${expected.length} counted moves and ${checkedAll} full score records against pinned Go (${fingerprint.toString(16).padStart(16, '0')}).`
);
