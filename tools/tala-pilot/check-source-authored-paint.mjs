import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const prefix = 'TALA_AUTHORED_PAINT ';
const tests = [
  'TestThemePaperPreservesOtherwiseTransparentWedge',
  'TestSubpixelStepOutlineStillShowsTransition',
];
const observations = await Promise.all([
  observeSourceTest(d2, {
    observer: 'trace-source-authored-edges-test.go.txt',
    testPattern: '^(TestPilotSourceCSSPaintAlpha|TestPilotSourceBoardCSS)$',
  }),
  observeSourceTest(d2, {
    observer: 'trace-source-board-continuation-test.go.txt',
    testPattern: `^(${tests.join('|')})$`,
    sourceHooks: {
      'large_routing_test.go': (source) => {
        const statement =
          'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
        assert.equal(source.split(statement).length, 2);
        return source.replace(statement, 'return observeAuthoredPaintLayout(t, ctx, g, seed)');
      },
    },
  }),
]);
const rows = observations
  .flat()
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/paint-pinned.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
const results = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-paint'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ input }) => input)),
  })
);
assert.equal(results.length, rows.length);
for (const [index, { name, expected }] of rows.entries()) {
  assert.deepEqual(results[index], expected, `${index}: ${name}`);
}
const layouts = rows.filter((row) => row.input.mode === 'layout');
const boards = rows.filter((row) => row.input.mode === 'board');
const alpha = rows.find((row) => row.input.mode === 'alpha');
console.log(
  `${layouts.length} authored paint layouts, ${boards.length} board anchor cases, and ${alpha.expected.length} CSS alpha bounds match Go.`
);
