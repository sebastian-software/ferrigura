import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust, only] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-stable-transaction-test.go.txt',
  packageName: 'layoutgraph',
  testPattern:
    '^Test(PilotSourceStableTransactions|StableStructureCommitsMatchLegacy|CommitFastPathsMatchDoneLessContext|CommitUnitsDoNotDependOnMapOrder|ContainerCheckOrder)$',
});
const prefix = 'TALA_SOURCE_STABLE_TRANSACTION ';
const captures = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(captures.length, 790);
const cases = only ? captures.filter(({ name }) => name.includes(only)) : captures;
assert(cases.length > 0);
let total = 0;
for (let index = 0; index < cases.length; index += 20) {
  const chunk = cases.slice(index, index + 20);
  for (const candidate of [true, false]) {
    const batch = candidate ? chunk : chunk.filter(({ input }) => !input.countRejected);
    if (batch.length === 0) continue;
    const input = batch.map(({ name, input }) => {
      if (candidate) return input;
      return name.startsWith('stable-family-true-')
        ? { ...input, stableStructure: false }
        : { ...input, signal: false };
    });
    const actual = JSON.parse(
      execFileSync(resolve(rust), ['--source-stable-transactions'], {
        input: JSON.stringify(input),
        encoding: 'utf8',
        timeout: 20_000,
        maxBuffer: 8_000_000,
      })
    );
    assert.equal(actual.length, batch.length);
    for (const [slot, { name, digest }] of batch.entries()) {
      const actualDigest = createHash('sha256').update(JSON.stringify(actual[slot])).digest('hex');
      assert.equal(actualDigest, digest, `${name} ${candidate ? 'signal' : 'legacy'}`);
      total += actual[slot].length;
    }
  }
}
console.log(
  `Matched ${total} pinned source StableStructure and signal transaction outcomes across ${cases.length} graph histories.`
);
