// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-scoring-scratch-test.go.txt',
  packageName: 'placementcost',
  testPattern: '^TestPooledScoringScratchIsBounded$',
  sourceHooks: {
    'pool_bounds_test.go'(source) {
      for (const [anchor, indent, name, value] of [
        ['putEdgeScratch(small)', '\t', '"small edge scratch"', 'small'],
        ['putEdgeScratch(s)', '\t\t', 'name', 's'],
        ['if ws.retainable() {', '\t', '"oversized symmetry workspace"', 'ws'],
        ['if !ws.retainable() {', '\t', '"small symmetry workspace"', 'ws'],
      ]) {
        assert.equal(source.split(anchor).length, 2, anchor);
        const emit = `observeScoringPool(${name}, ${value}.retainable())`;
        source = source.replace(anchor, `${emit}\n${indent}${anchor}`);
      }
      return source;
    },
  },
});

function observations(lines) {
  const prefix = 'TALA_SOURCE_SCORING_POOL ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => line.slice(line.indexOf(prefix) + prefix.length))
    .sort();
}

const native = execFileSync(
  resolve(nativeTests),
  ['source_scoring_pool', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
const expected = observations(source);
assert.equal(expected.length, 8);
assert.deepEqual(observations(native), expected);
console.log('Matched eight scoring scratch retention and rejection cases against pinned Go.');
