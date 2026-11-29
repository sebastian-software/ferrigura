import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-node-symmetry-test.go.txt',
  packageName: 'placementcost',
  testPattern:
    '^Test(PilotSourceNodeSymmetry|SymmetryFrameMembershipRepresentationsAgree|SymmetryCanceledDuringPairScan)$',
});
const prefix = 'TALA_SOURCE_NODE_SYMMETRY ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 122);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-node-symmetry'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
    maxBuffer: 8_000_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.equal(actual[index].length, expected.length, name);
  for (const [query, value] of expected.entries()) {
    assert.deepEqual(actual[index][query], value, `${name} query ${query}`);
  }
}
const queries = actual.flat().length;
console.log(
  `Matched ${queries} source local, pair, and ordered symmetry evaluations and polling checkpoints across ${cases.length} graphs.`
);
