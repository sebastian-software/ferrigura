import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-placement-transaction-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestPilotSourcePlacementTransaction$',
});
const prefix = 'TALA_SOURCE_PLACEMENT_TRANSACTION ';
const captures = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(captures.length, 73);
for (const { name, expected, input } of captures) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-placement-transaction'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
    })
  );
  assert.deepEqual(actual, expected, name);
}
console.log(
  `Matched ${captures.length} no-route placement transaction snapshots and work checkpoints.`
);
