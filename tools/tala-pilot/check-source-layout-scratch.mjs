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

function inSubtest(text, name, observe) {
  const marker = `t.Run("${name}", func(t *testing.T) {`;
  const begin = text.indexOf(marker);
  assert(begin >= 0, name);
  const start = begin + marker.length;
  const end = text.indexOf('\n\t})', start);
  assert(end > start, name);
  return text.slice(0, start) + observe(text.slice(start, end)) + text.slice(end);
}

const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-layout-scratch-test.go.txt',
  packageName: 'layoutgraph',
  testPattern:
    '^Test(OverlapExceptionScratchReleasesGraphReferences|PooledLayoutScratchDropsReferencesAfterAnAbortedWalk|PooledLayoutScratchIsBounded)$',
  sourceHooks: {
    'pool_bounds_test.go'(text) {
      for (const [section, label, small] of [
        ['descendantWalk', 'descendant', true],
        ['connectedSet', 'connected', false],
        ['preflight', 'preflight', true],
      ]) {
        text = inSubtest(text, section, (body) => {
          const first = 'for _, grow := range ';
          const before = small ? `observeBoundedLayoutScratch("small ${label}", true)\n\t\t` : '';
          body = replace(body, first, `${before}for index, grow := range `);
          const assertion = /^\t\t\tassertNotPooled\(.+\)$/m.exec(body)?.[0];
          assert(assertion);
          return replace(
            body,
            assertion,
            `${assertion}\n\t\t\tobserveIndexedLayoutScratch("${label}", index)`
          );
        });
      }
      for (const [section, label] of [
        ['parentRelation', 'parent relation'],
        ['recordStack', 'record stack'],
        ['transactionEdgeSet', 'transaction edge set'],
        ['overlapExceptions', 'overlap'],
      ]) {
        text = inSubtest(text, section, (body) => {
          const small =
            section === 'parentRelation'
              ? '\n\t\tobserveBoundedLayoutScratch("small parent relation", true)'
              : '';
          return body + small + `\n\t\tobserveBoundedLayoutScratch("${label}", false)`;
        });
      }
      const marker = '\n\t}\n\tqueue := stale()';
      return replace(text, marker, '\n\t\tobserveAbortedLayoutScratch(name)' + marker);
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
  'source_layout_scratch_bounds',
].flatMap((test) =>
  execFileSync(resolve(nativeTests), [test, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    stdio: ['ignore', 'pipe', 'pipe'],
  }).split('\n')
);
function entries(lines) {
  const prefix = 'TALA_SOURCE_LAYOUT_SCRATCH ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => line.slice(line.indexOf(prefix) + prefix.length))
    .sort();
}
const expected = entries(observed);
assert.equal(expected.length, 25);
assert.deepEqual(entries(native), expected);
console.log(
  'Matched 25 bounded scratch, overlap release and aborted-walk cases against pinned Go.'
);
