// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(
  checkout && (nativeTests || capture),
  'Pass the pinned D2 checkout and the native test executable.'
);
const prefix = 'TALA_SOURCE_SNAPSHOT_REUSE ';
const receipts = (lines) =>
  lines
    .flatMap((line) => {
      const start = line.indexOf(prefix);
      return start < 0 ? [] : [line.slice(start + prefix.length)];
    })
    .sort();

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-position-snapshots-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^TestOptimizer(PositionSnapshotSingleRootParity|SpeculativeSwapSnapshotParity|SpeculativeSwapRestoresCallbackFailure)$',
  sourceHooks: {
    'snapshot_reuse_test.go': (code) => {
      const single = 'for _, count := range []int{0, 1, 12, 128} {';
      const swap = 'for _, count := range []int{1, 12, 128} {';
      const compare = 'if !reflect.DeepEqual(got, want) || fmt.Sprint(gotErr)';
      const callback =
        'err := withOptimizerPositionsSwapped(root, graph.Nodes[1], mustOptimizerGuard(t), func() error {';
      const change = 'root.TopLeft.X += 100';
      const boundary = 'func TestOptimizerSpeculativeSwapSnapshotParity';
      const failure = 'func TestOptimizerSpeculativeSwapRestoresCallbackFailure';
      for (const anchor of [single, swap, callback, change, boundary, failure]) {
        assert.equal(code.split(anchor).length, 2, anchor);
      }
      const [first, remaining] = code.split(boundary);
      const [second, third] = remaining.split(failure);
      assert.equal(first.split(compare).length, 2);
      assert.equal(second.split(compare).length, 2);
      const begin = (kind) => `
        digest, rows := snapshotReuseInitial, 0
        defer func() { reportSnapshotReuse("${kind}", count, rows, digest) }()`;
      const record =
        'snapshotReuseCase(&digest, cancelAt, limit, ag, ac, gotErr, got)\n\t\t\t\trows++\n\t\t\t\t';
      const callbackCheck = '\t\trequireExactOptimizerPositions(t, original)';
      assert.equal(third.split(callbackCheck).length, 2);
      return (
        first.replace(single, single + begin('capture')).replace(compare, record + compare) +
        boundary +
        second.replace(swap, swap + begin('swap')).replace(compare, record + compare) +
        failure +
        third
          .replace(
            'callbackReached := false',
            'callbackReached := false\n\t\tguard := mustOptimizerGuard(t)\n\t\tvar observed uint64'
          )
          .replace(callback, callback.replace('mustOptimizerGuard(t)', 'guard'))
          .replace(change, change + '\n\t\t\t\tobserved = snapshotReuseGraphGeometry(graph)')
          .replace(
            callbackCheck,
            callbackCheck + '\n\t\treportSnapshotCallback(panicCallback, observed, guard, graph)'
          )
      );
    },
  },
});
const expected = receipts(source);
assert.equal(expected.filter((row) => /^capture \d+ rows=120 /.test(row)).length, 4);
assert.equal(expected.filter((row) => /^swap \d+ rows=240 /.test(row)).length, 3);
assert.equal(expected.filter((row) => row.startsWith('callback ')).length, 2);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/candidate_motion/tests/snapshot-receipts.txt',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const native = spawnSync(
    resolve(nativeTests),
    [
      'optimizer_geometry::candidate_motion::tests::snapshot_reuse::',
      '--nocapture',
      '--test-threads=1',
    ],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SNAPSHOT_REUSE_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.equal(native.status, 0, native.error?.message ?? native.stdout + native.stderr);
  assert.match(native.stdout, /test result: ok\. 3 passed;/);
  assert.deepEqual(receipts(native.stdout.split('\n')), expected);
}
console.log(
  'Matched 480 original snapshot cases, 720 original speculative swaps, and both callback failures.'
);
