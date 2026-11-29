// Compare the native renderer ABI with the pinned Go buildLayoutPatch and D2 label projection.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-projection-test.go.txt',
  testPattern:
    '^Test(PilotSourceProjection|EdgePatchPreservesReverseArrowSemantics|EdgePatchDropsOnlyRedundantPolylinePoints|LayoutPatchRemovesOnlyConsumedSequenceEdges|LayoutPatchFailureLeavesD2GraphUnchanged|ObjectPatchPreservesFontSizeScalar)$',
});
const prefix = 'TALA_SOURCE_PROJECTION ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 46);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-projection'], {
    input: `[${cases.map(({ input }) => input).join(',')}]`,
    encoding: 'utf8',
    timeout: 20_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(
  `Matched ${cases.length} source renderer projections, including invalid geometry and cancellation checkpoints.`
);
