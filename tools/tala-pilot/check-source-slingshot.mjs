import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const prefix = 'FERRIGURA_SLINGSHOT ';
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-slingshot-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^(TestFerriguraSourceSlingshot|TestSlingshot|TestFillPath|TestPreferLaunchingVertically|TestSlingshotCanceledDuring[LS]Enumeration)$',
});
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 84);
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-slingshot'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(cases.map(({ input }) => input)),
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(
  `Matched ${cases.length} pinned slingshot paths, ports, cost bits, work and cancellation outcomes.`
);
