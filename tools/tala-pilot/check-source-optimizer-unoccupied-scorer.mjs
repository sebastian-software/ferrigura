// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-optimizer-unoccupied-scorer-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestScorerMatchesNodeEdgeLength$',
  sourceHooks: {
    'optimizer_unoccupied_test.go'(text) {
      const compare = 'if math.Float64bits(score) != math.Float64bits(want) {';
      assert.equal(text.split(compare).length, 2);
      const emit = 'observeSourceOptimizerScorer(trial, k, node, score)';
      return text.replace(compare, emit + '\n\t\t\t' + compare);
    },
  },
});

const rust = execFileSync(
  resolve(nativeTests),
  ['source_optimizer_reused_scorer_matches_scalar_edge_length', '--nocapture', '--test-threads=1'],
  {
    encoding: 'utf8',
    timeout: 60_000,
    env: { ...process.env, TALA_TRACE_OPTIMIZER_SCORER: '1' },
  }
).split('\n');

function observations(lines) {
  const prefix = 'TALA_SOURCE_OPTIMIZER_SCORER ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => line.slice(line.indexOf(prefix) + prefix.length));
}

const expected = observations(source);
const actual = observations(rust);
assert.equal(expected.length, 1200);
assert.equal(actual.length, expected.length);
for (let index = 0; index < expected.length; index++) {
  assert.equal(actual[index], expected[index], `optimizer score ${index}`);
}
let fingerprint = 0xcbf2_9ce4_8422_2325n;
for (const row of expected) {
  for (const byte of Buffer.from(`${row}\n`)) {
    fingerprint = BigInt.asUintN(64, (fingerprint ^ BigInt(byte)) * 0x0100_0000_01b3n);
  }
}
console.log(
  `Matched ${expected.length} repeatedly moved optimizer scores against pinned Go (${fingerprint.toString(16).padStart(16, '0')}).`
);
