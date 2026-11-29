import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const prefix = 'TALA_AUTHORED_FONT ';
const statement = 'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
const replace = (source, search, seed) => {
  assert.equal(source.split(search).length, 2);
  return source.replace(search, `return observeAuthoredFontLayout(t, ctx, g, ${seed})`);
};
const output = await observeSourceTest(d2, {
  observer: 'trace-source-board-continuation-test.go.txt',
  testPattern:
    '^(TestPrescaleRetainsAuthoredFont|TestIsolatedTextLoopKeepsMeasuredSize|TestRepeatedLayoutKeepsAutomaticFontsAdjustable)$',
  sourceHooks: {
    'large_routing_test.go': (source) => replace(source, statement, 'seed'),
    'prescale_font_test.go': (source) =>
      replace(source, statement.replace('{seed}', '{1}'), '1').replace(
        '\n\t"github.com/d2lang/d2/d2layouts/d2talalayout"',
        ''
      ),
  },
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 25);
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const pinned = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/font-pinned.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(pinned, 'utf8')));
}
const results = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-fonts'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ name, input, seed }) => ({ name, input, seed }))),
  })
);
assert.equal(results.length, rows.length);
for (const [index, { name, expected }] of rows.entries()) {
  assert.deepEqual(results[index], expected, `${index}: ${name}`);
}
console.log(`${rows.length} authored graph prescale and repeated-font layouts match Go.`);
