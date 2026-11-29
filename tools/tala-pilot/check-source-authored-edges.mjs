import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [, , d2, native, fixture] = process.argv;
const prefix = 'SOURCE_AUTHORED_EDGE ';
const tests = [
  'TestPilotSourceAuthoredEdges',
  'TestTranslateGraphBoundsAndValidatesEdges',
  'TestTranslateGraphBoundsSQLColumnsAndIndices',
  'TestTranslateGraphAcceptsOnlyGeneratedLifelineForm',
];
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-edges-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 22);
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-edges'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ input }) => input)),
  })
);
for (const [index, { name, expected }] of rows.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
if (fixture) {
  await writeFile(
    resolve(fixture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
}
console.log(`${rows.length} authored edge, SQL-column and lifeline comparisons match Go.`);
