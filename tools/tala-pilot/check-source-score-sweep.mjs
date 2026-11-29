import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-score-sweep-test.go.txt',
  packageName: 'placementcost',
  testPattern:
    '^(TestPilotSourceSweepScorer|TestNodeEdgeLengthSweepScorerMatchesNodeEdgeLength|TestNodeEdgeLengthSweepScorerPollsLikeNodeEdgeLengthWithoutDone)$',
});
const prefix = 'TALA_SOURCE_SWEEP ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 41);
let scores = 0;
for (const { trial, input, expected } of cases) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-score-sweep'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
      stdio: ['pipe', 'pipe', 'pipe'],
    })
  );
  assert.equal(actual.length, expected.length, `trial ${trial}`);
  for (const [sweep, rows] of actual.entries()) {
    for (const [step, score] of rows.entries()) {
      assert.deepEqual(
        score,
        expected[sweep][step],
        `trial ${trial}, node ${input.sweeps[sweep].node}, sweep ${sweep}, step ${step}`
      );
      scores++;
    }
  }
}
console.log(`Matched ${scores} candidate scores and observable polls of the actual source sweeps.`);
