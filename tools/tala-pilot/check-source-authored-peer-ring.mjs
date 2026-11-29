import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const name = 'TestBidirectionalPeerRingKeepsCenteredArrivals';
const prefix = 'TALA_AUTHORED_PEER_RING ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-edges-test.go.txt',
  testPattern: `^${name}$`,
  sourceHooks: {
    'selected_routes_test.go': (source) => {
      const call = 'if err := DefaultLayout(t.Context(), g); err != nil {';
      const checked = 'for _, edge := range g.Edges {';
      assert.equal(source.split(call).length, 2);
      assert.equal(source.split(checked).length, 2);
      return source
        .replace(call, `ring := captureBoardInput(g)\n  ${call}`)
        .replace(checked, `emitSourceSelectedPeerRing(t, ring, g)\n  ${checked}`);
    },
  },
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 1);
const [row] = rows;
assert.equal(row.name, name);
if (capture) {
  await writeFile(resolve(capture), JSON.stringify(row) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/peer-ring.json',
    import.meta.url
  );
  assert.deepEqual(row, JSON.parse(await readFile(fixture, 'utf8')));
}
const [actual] = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify([{ input: row.input }]),
  })
);
assert.deepEqual(
  actual.objects.map(({ topLeft, size }) => [...topLeft, ...size]),
  row.boxes
);
assert.deepEqual(
  actual.edges.map(({ points }) => points),
  row.routes
);
console.log('The authored default-selection peer ring preserves all four centered arrivals.');
