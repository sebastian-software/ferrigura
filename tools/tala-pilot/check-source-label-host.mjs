import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const lines = await observeSourceTest(checkout, {
  observer: 'trace-source-label-host-test.go.txt',
  packageName: 'labeling',
  testPattern: '^TestPilotSourceLabelHost$',
});
const prefix = 'TALA_SOURCE_LABEL_HOST ';
const cases = lines
  .filter((value) => value.startsWith(prefix))
  .map((value) => JSON.parse(value.slice(prefix.length)));
assert.equal(cases.length, 230);
const results = JSON.parse(
  execFileSync(resolve(rust), ['--source-label-host'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
    maxBuffer: 8_000_000,
  })
);
assert.equal(results.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(results[index], expected, name);
}
console.log(`Matched ${cases.length} pinned caption/icon geometry and shape policy checkpoints.`);
