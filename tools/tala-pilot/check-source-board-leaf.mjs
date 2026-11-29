import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const prefix = 'TALA_BOARD_LEAF ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-board-leaf-test.go.txt',
  testPattern:
    '^(TestBoardLeafUsesExportedFaces|TestBoardLeafDeclinesBlockedPorts|TestBoardLeafClearsPaintedNodesAndWires|TestPilotSourceBoardLeafTangency)$',
  sourceHooks: {
    'board_leaf_test.go': (source) => {
      assert.equal(source.split('placeBoardLeaf(').length - 1, 5);
      assert.equal(source.split('boardLeafFits(').length - 1, 2);
      return source
        .replaceAll('placeBoardLeaf(', 'observeBoardLeafPlacement(t, ')
        .replaceAll('boardLeafFits(', 'observeBoardLeafFit(t, ');
    },
  },
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 21);
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const pinned = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/board/pinned-leaf.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(pinned, 'utf8')));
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
  assert.deepEqual(results[index], expected, `${index}: ${name}`);
}
console.log(`${rows.length} source board leaf placements and clearance decisions match Go.`);
