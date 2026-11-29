// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-ports-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestPilotSourceOvg(Ports|Intersections)$',
});
const prefix = 'TALA_SOURCE_OVG_PORTS ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 105);
const actual = JSON.parse(execFileSync(resolve(rust), ['--source-ovg-ports'], {
  input: JSON.stringify(cases.map(({ input }) => input)),
  encoding: 'utf8',
  timeout: 20_000,
}));
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log('Matched 95 source OVG port fixtures and 7 intersection sweeps and 3 edge-fill sweeps, including exact work.');
