// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(text, marker, replacement) {
  assert.equal(text.split(marker).length, 2, marker);
  return text.replace(marker, replacement);
}

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-transaction-release-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestReleasedCloneKeepsSourceOverlapSet$',
  sourceHooks: {
    'container_memo_test.go'(text) {
      const name = 'func TestReleasedCloneKeepsSourceOverlapSet(';
      const start = text.indexOf(name);
      assert(start >= 0, name);
      let body = text.slice(start);
      const release = 'clone.Release()';
      body = replace(body, release,
        `${release}\n\tgeometrySpare, overlapSpare := len(g.spareGraphStates), len(g.spareOverlapSets)`);
      const end = 'require.Same(t, set, txn.PriorGraphState.existingOverlaps)';
      body = replace(body, end, end + '\n\tobserveReleasedClone(g, geometrySpare, overlapSpare)');
      return text.slice(0, start) + body;
    },
  },
});

const native = execFileSync(resolve(nativeTests), [
  'source_released_geometry_clone_keeps_the_source_overlap_set', '--nocapture',
], { encoding: 'utf8', timeout: 60_000 }).split('\n');

function records(lines) {
  const prefix = 'TALA_SOURCE_TRANSACTION_RELEASE ';
  return lines.filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = records(source);
assert.equal(expected.length, 1);
assert.deepEqual(records(native), expected);
console.log('Matched the released clone, retained source overlap set and recycled geometry against pinned Go.');
