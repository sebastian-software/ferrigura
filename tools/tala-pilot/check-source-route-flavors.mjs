// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust, oracle] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-route-flavors-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestPilotSourceRouteFlavors$',
});
const prefix = 'TALA_SOURCE_ROUTE_FLAVORS ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert(cases.length >= 60, 'Expected direct source order and candidate witnesses.');
if (oracle) await writeFile(resolve(oracle), `${JSON.stringify(cases)}\n`);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-route-flavors'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 30_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(`Matched ${cases.length} Go edge-order, distance and route-flavor decision witnesses.`);
