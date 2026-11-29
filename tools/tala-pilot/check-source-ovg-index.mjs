// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-index-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^(TestFerriguraObserveOVGIndex.*|TestOVGPortDirectionFilter.*|TestOVGProximityIndexDoesNotChargeEliminatedComparisons|TestOVGPortIndexDoesNotChargeEliminatedComparisons|TestOVGIndexConstructionConsumesBudgetsAndCancels)$',
});
const rust = execFileSync(
  resolve(nativeTests),
  ['source_ovg_port_direction_filter', 'source_ovg_sparse_', 'source_ovg_index_construction', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 },
).split('\n');

const prefix = 'TALA_OVG_INDEX ';
const observations = (lines) => lines.filter((line) => line.includes(prefix))
  .map((line) => line.slice(line.indexOf(prefix) + prefix.length)).sort();
const expected = observations(go);
assert.equal(expected.length, 12);
assert.deepEqual(observations(rust), expected);
console.log(`Matched ${expected.length} pinned Go OVG filter and index receipts. ${expected.join('; ')}`);
