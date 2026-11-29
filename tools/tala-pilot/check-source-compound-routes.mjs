// Verify preservation against the pinned compound proposal and refinement.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, rust] = process.argv.slice(2);
assert(d2 && rust, 'Pass the pinned D2 checkout and the native probe.');
const prefix = 'TALA_SOURCE_COMPOUND_ROUTES ';
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-compound-routes-test.go.txt',
  packageName: 'engine',
  testPattern:
    '^(TestPilotSourceCompoundRoutes|TestCompoundRefinementPreservesSelectedExternalRoutesAndCurves)$',
});
const cases = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 10, 'Missing compound route cases.');
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-compound-routes'], {
    encoding: 'utf8',
    input: JSON.stringify(cases.map((row) => row.input)),
  })
);
assert.equal(actual.length, cases.length);
for (const [index, row] of cases.entries()) assert.deepEqual(actual[index], row.expected, row.name);
console.log(
  `${cases.length} native compound route preservation cases match Go geometry and retained inputs.`
);
