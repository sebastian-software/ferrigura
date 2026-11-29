// Compare complete coordinate stages against the pinned Go engine.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-coordinate-stage-test.go.txt',
  packageName: 'engine',
  testPattern: '^TestPilotSourceCoordinateRescale$',
});
const prefix = 'TALA_SOURCE_COORDINATE ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 16);
const actual = JSON.parse(execFileSync(resolve(rust), ['--source-coordinate-stage'], {
  input: JSON.stringify(cases.map(({ input }) => input)),
  encoding: 'utf8',
  timeout: 20_000,
}));
assert.equal(actual.length, cases.length);
for (const [{ name, expected }, result] of cases.map((item, index) => [item, actual[index]])) {
  assert.deepEqual(result, expected, name);
}
console.log(`Matched ${cases.length} source Rescale checkpoints after cleanup and on raw graph views.`);
