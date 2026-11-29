import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const prefix = 'SOURCE_AUTHORED_BOARD ';
const tests = [
  'TestPilotSourceBoardAlignment',
  'TestBoardAnchorsPreferScopedIdentity',
  'TestBoardOffsetVotingAndRounding',
  'TestBoardAlignmentCoordinateBounds',
  'TestBoardAlignmentRejectsMalformedGeometry',
  'TestContinueBoardRejectsNilContext',
  'TestBoardAlignmentRestoresGeometryWhenLocalSearchIsCanceled',
];
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-edges-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
});
const rows = output.filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
if (capture) {
  await writeFile(resolve(capture), '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/board/pinned-cases.json',
    import.meta.url,
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
const results = JSON.parse(execFileSync(resolve(native), ['--source-board-alignment'], {
  encoding: 'utf8', timeout: 60_000, input: JSON.stringify(rows.map(({ input }) => input)),
}));
assert.equal(results.length, rows.length);
for (const [index, { name, expected }] of rows.entries()) {
  assert.deepEqual(results[index], expected, name);
}
console.log(`${rows.length} authored board alignment cases match Go.`);
