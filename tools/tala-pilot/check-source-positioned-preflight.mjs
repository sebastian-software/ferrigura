import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const lines = await observeSourceTest(checkout, {
  observer: 'trace-source-positioned-preflight-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestPilotSourcePositionedPreflight$',
});
const prefix = 'TALA_SOURCE_POSITIONED_PREFLIGHT ';
const cases = lines
  .filter((value) => value.startsWith(prefix))
  .map((value) => JSON.parse(value.slice(prefix.length)));
assert.equal(cases.length, 40);
const results = JSON.parse(
  execFileSync(resolve(rust), ['--source-positioned-preflight'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
  })
);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(results[index], expected, name);
}
console.log(`Matched ${cases.length} positioned graph validation and route polling checkpoints.`);
