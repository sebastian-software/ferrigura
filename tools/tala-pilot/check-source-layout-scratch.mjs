// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-layout-scratch-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^Test(OverlapExceptionScratchReleasesGraphReferences|PooledLayoutScratchDropsReferencesAfterAnAbortedWalk)$',
  sourceHooks: {
    'pool_bounds_test.go'(text) {
      const marker = '\n\t}\n\tqueue := stale()';
      assert.equal(text.split(marker).length, 2);
      return text.replace(marker,
        '\n\t\tobserveAbortedLayoutScratch(name)' + marker);
    },
    'overlap_scratch_test.go'(text) {
      const marker = 'releaseOverlapExceptions(scratch)';
      assert.equal(text.split(marker).length, 2);
      return text.replace(marker, marker + '\n\t\tobserveSourceOverlapRelease(count, scratch)');
    },
  },
});

const native = [
  'source_overlap_exception_scratch_releases_graph_slots',
  'source_layout_scratch_aborted',
].flatMap((test) => execFileSync(resolve(nativeTests), [
  test, '--nocapture', '--test-threads=1',
], { encoding: 'utf8', timeout: 60_000, stdio: ['ignore', 'pipe', 'pipe'] }).split('\n'));
function entries(lines) {
  const prefix = 'TALA_SOURCE_LAYOUT_SCRATCH ';
  return lines.filter((line) => line.includes(prefix))
    .map((line) => line.slice(line.indexOf(prefix) + prefix.length)).sort();
}
const expected = entries(observed);
assert.equal(expected.length, 5);
assert.deepEqual(entries(native), expected);
console.log('Matched both overlap releases and three aborted-walk scratch cleanups against pinned Go.');
