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
  testPattern: '^TestPilotSourceCoordinate(Rescale|Normalize)$',
});
const prefix = 'TALA_SOURCE_COORDINATE ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const rescaleCases = cases.filter(({ input }) => !JSON.parse(input).normalize).length;
const normalizeCases = cases.length - rescaleCases;
assert.equal(rescaleCases, 16);
assert.equal(normalizeCases, 90);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-coordinate-stage'], {
    input: `[${cases.map(({ input }) => input).join(',')}]`,
    encoding: 'utf8',
    timeout: 20_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(
  `Matched ${rescaleCases} source Rescale and ${normalizeCases} source Normalize checkpoints.`
);
