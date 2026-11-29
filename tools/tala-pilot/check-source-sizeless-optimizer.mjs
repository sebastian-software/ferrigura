import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust, rustTests] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const sourceHooks = {
  'sizeless_optimizer.go': (source) => {
    const boundary = 'if optim == nil || optim.g == nil {';
    assert.equal(source.split(boundary).length, 2);
    return source.replace(
      boundary,
      `defer pilotObserveSizelessPassWork(ctx, guard)\n\t${boundary}`
    );
  },
};
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-sizeless-optimizer-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^(TestPilotSourceSizelessOptimizerPass|TestSizelessOptimizerLowLimitRestoresExactState|TestSizelessOptimizerMidMutationCancellationRestoresExactState|TestSizelessOptimizerRebuildsOccupancyAfterCancellation)$',
  sourceHooks,
});
const prefix = 'TALA_SOURCE_SIZELESS_PASS ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 11);
for (const { name, input, expected } of cases) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-sizeless-optimizer'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
      stdio: ['pipe', 'pipe', 'pipe'],
    })
  );
  assert.deepEqual(actual, expected, name);
}
console.log(
  `Matched ${cases.length} live sizeless passes, work/polls, rollback, occupancy, and Go random draws.`
);

if (rustTests) {
  const stock = await observeSourceTest(checkout, {
    observer: 'trace-source-sizeless-optimizer-test.go.txt',
    packageName: 'placement',
    testPattern:
      '^(TestPilotSourceSizelessOccupancyMatrix|TestSizelessOccupiedLogMatchesSnapshot)$',
    sourceHooks,
  });
  const native = execFileSync(
    resolve(rustTests),
    [
      '--exact',
      'layout_graph::source_views::sizeless_optimizer::matrix::sizeless_occupied_log_matches_snapshot',
      '--nocapture',
    ],
    { encoding: 'utf8', maxBuffer: 4_000_000, timeout: 60_000 }
  ).split('\n');
  const matrixPrefix = 'TALA_SOURCE_SIZELESS_OCCUPANCY ';
  const matrix = (lines) =>
    lines
      .filter((line) => line.startsWith(matrixPrefix))
      .map((line) => JSON.parse(line.slice(matrixPrefix.length)));
  const expected = matrix(stock);
  const actual = matrix(native);
  assert.equal(expected.length, 900);
  assert.equal(actual.length, expected.length);
  for (let i = 0; i < expected.length; i++) {
    const [seed, pass] = expected[i];
    assert.deepEqual(actual[i], expected[i], `Seed ${seed}, pass ${pass}`);
  }
  console.log(`Matched ${actual.length} repeated passes with both occupancy rollback modes.`);
}
