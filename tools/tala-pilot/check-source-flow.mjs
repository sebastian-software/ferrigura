import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-flow-test.go.txt',
  packageName: 'placementcost',
  testPattern:
    '^Test(PilotSourceFlow|FlowContinuity\\w+|FlowBranchesRewardAngularRoomForFanInAndFanOut)$',
});
const prefix = 'TALA_SOURCE_FLOW ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 406);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-flow-continuity'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
    maxBuffer: 8_000_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(`Matched ${cases.length} source FlowContinuity evaluations and lazy TurnCost bits.`);
