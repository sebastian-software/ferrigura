import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const tests = [
  'TestQuietSkipsMatchFullSearch',
  'TestIdleLevelsMatchFullPasses',
  'TestKnownNoOpCompactionsMatchFullSchedule',
  'TestScoreMemoPlacementMatchesWithout',
  'TestPilotSourceQuietPlacement',
];
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-quiet-placement-test.go.txt',
  packageName: 'placement',
  testPattern: `^(${tests.join('|')})$`,
});
const prefix = 'TALA_SOURCE_QUIET ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 240);
for (const { input, expected } of cases) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-quiet-placement'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 60_000,
    })
  );
  const name = `seed ${input.seed}, ${input.mode}`;
  assert.equal(actual.status, expected.status, name);
  if (actual.geometry !== expected.geometry) {
    const placed = actual.geometry.split(';');
    const source = expected.geometry.split(';');
    const index = placed.findIndex((value, i) => value !== source[i]);
    assert.fail(
      `${name}, body ${index} (length ${placed.length}/${source.length}): ${placed[index]} versus ${source[index]}`
    );
  }
  assert.equal(actual.work, expected.work, `${name}, transaction work`);
  assert.equal(actual.isolated, expected.isolated, `${name}, isolated nodes`);
  assert.deepEqual(actual.counts, expected.counts, name);
  assert.equal(actual.counts.mismatches, 0, name);
}
console.log(
  `Matched ${cases.length} source placement replays with exact geometry, transaction work, and verification counts.`
);
