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
  'TestMovedBoardPanels',
  'TestBoardOffsetVotingAndRounding',
  'TestBoardAlignmentCoordinateBounds',
  'TestBoardAlignmentRejectsMalformedGeometry',
  'TestContinueBoardRejectsNilContext',
  'TestBoardAlignmentRestoresGeometryWhenLocalSearchIsCanceled',
];
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-edges-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
  sourceHooks: {
    'board_reparent_test.go': (source) => {
      const accepted = 'panels, wires := movedBoardPanels(old.g, cur.g)';
      const others = 'if p, w := movedBoardPanels(old.g, cur.g);';
      const observe = 'emitMovedBoardPanelCase(t, old.g, cur.g)';
      assert.equal(source.split(accepted).length, 2);
      assert.equal(source.split(others).length, 3);
      return source
        .replace(accepted, `${observe}\n${accepted}`)
        .replaceAll(others, `${observe}\n${others}`);
    },
  },
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixtures = ['pinned-reparent', 'pinned-cases'].map(
    (name) =>
      new URL(
        `../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/board/${name}.json`,
        import.meta.url
      )
  );
  const expected = (
    await Promise.all(fixtures.map(async (fixture) => JSON.parse(await readFile(fixture, 'utf8'))))
  ).flat();
  assert.deepEqual(rows, expected);
}
const results = JSON.parse(
  execFileSync(resolve(native), ['--source-board-alignment'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ input }) => input)),
  })
);
assert.equal(results.length, rows.length);
for (const [index, { name, expected }] of rows.entries()) {
  assert.deepEqual(results[index], expected, name);
}
console.log(`${rows.length} authored board alignment cases match Go.`);
