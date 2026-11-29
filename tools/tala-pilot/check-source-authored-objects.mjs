import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [, , d2, native, fixture] = process.argv;
const prefix = 'SOURCE_AUTHORED_OBJECT ';
const tests = [
  'TestPilotSourceAuthoredObjects',
  'TestTranslateGraphUsesObjectBeforeNearConstant',
  'TestTranslateGraphUsesObjectBeforeReservedNearPart',
  'TestFindD2ObjectRejectsNilMappedChild',
  'TestTranslateGraphRejectsInvalidIntegerAttributes',
  'TestTranslateGraphRejectsIndependentTopAndLeftConstraints',
  'TestLayoutPreservesFixedSingletonPosition',
  'TestTranslateGraphRejectsInvalidObjectGeometry',
];
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-objects-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 26);
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-objects'], {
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
console.log(`${rows.length} authored object geometry and constraint comparisons match Go.`);
