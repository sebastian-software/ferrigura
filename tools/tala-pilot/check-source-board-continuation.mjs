import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const prefix = 'SOURCE_AUTHORED_CONTINUATION ';
// Read the same D2 programs as the pinned d2lib storyboard tests. Run Compile
// here so the unrelated Dagre and ELK test dependencies are unnecessary.
const sourcePath = resolve(d2, 'd2lib/layout_continuity_groups_test.go');
const source = await readFile(sourcePath, 'utf8');
function declaration(scope, name) {
  const expression = new RegExp(`const ${name} = \`([^\`]+)\``);
  const value = expression.exec(scope)?.[1];
  assert(value, `Missing pinned D2 program ${name}.`);
  return value;
}
function program(test, name) {
  const start = source.indexOf(`func ${test}(`);
  assert(start >= 0, `Missing pinned test ${test}.`);
  const next = source.indexOf('\nfunc ', start + 1);
  return declaration(source.slice(start, next < 0 ? source.length : next), name);
}
const fixtures = [
  ['compound edits', program('TestTALABoardContinuityCompoundEdits', 'source')],
  ['inserted gate', program('TestTALABoardContinuityInsertedGateHonorsFlow', 'source')],
  ['thin ports', program('TestTALABoardContinuityKeepsThinPortsAttached', 'src')],
  ['intact panel transfer', declaration(source, 'nestedContinuityExample')],
];
const reverse = program('TestTALABoardContinuityReversedDependencyHonorsFlow', 'edit');
for (const direction of ['down', 'up', 'right', 'left']) {
  fixtures.push([`reversed ${direction}`, `direction: ${direction}${reverse}`]);
}
const output = await observeSourceTest(d2, {
  observer: 'trace-source-board-continuation-test.go.txt',
  testPattern: '^TestPilotAuthoredBoardContinuations$',
  sourceHooks: {
    'large_routing_test.go': (body) =>
      body +
      `
func TestPilotAuthoredBoardContinuations(t *testing.T) {
  ruler, err := textmeasure.NewRuler()
  if err != nil { t.Fatal(err) }
  for _, row := range [][2]string{${fixtures
    .map(([name, text]) => `{${JSON.stringify(name)},\`${text}\`}`)
    .join(',')}} {
    t.Run(row[0], func(t *testing.T) {
      engine := "TALA"
      _, _, err := d2lib.Compile(t.Context(), row[1], &d2lib.CompileOptions{
        Ruler: ruler, Layout: &engine,
        LayoutResolver: func(string) (d2graph.LayoutGraph, error) {
          return d2talalayout.DefaultLayout, nil
        },
        LayoutContinuations: map[string]d2graph.LayoutContinuation{
          "tala": observeBoardContinuation(t, d2talalayout.ContinueBoard),
        },
      }, nil)
      if err != nil { t.Fatal(err) }
    })
  }
}
`,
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
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/board/pinned-continuation.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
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
console.log(`${rows.length} authored grouped and moved board continuations match Go.`);
