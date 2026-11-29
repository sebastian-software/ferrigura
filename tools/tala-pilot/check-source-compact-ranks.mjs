// Verify compact hierarchy admission on the unmodified pinned Go function.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, rust] = process.argv.slice(2);
assert(d2 && rust, 'Pass the pinned D2 checkout and the native probe.');
const prefix = 'TALA_SOURCE_COMPACT_RANK ';
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-compact-rank-test.go.txt',
  testPattern: '^TestPilotSourceCompactRankAdmission$',
});
const cases = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert(cases.length >= 60, 'Missing source rank admission cases.');
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-compact-ranks'], {
    encoding: 'utf8',
    input: JSON.stringify(cases.map((row) => row.input)),
  })
);
assert.equal(actual.length, cases.length);
for (const [index, row] of cases.entries()) assert.deepEqual(actual[index], row.expected, row.name);
console.log(
  `${cases.length} native compact hierarchy admissions match Go with exact cancellation polls.`
);
