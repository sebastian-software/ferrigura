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
  testPattern:
    '^Test(ReleasedCloneKeepsSourceOverlapSet|ReleasedTransactionStorageIsReusedExactly)$',
  sourceHooks: {
    'container_memo_test.go'(text) {
      const name = 'func TestReleasedCloneKeepsSourceOverlapSet(';
      const start = text.indexOf(name);
      assert(start >= 0, name);
      let body = text.slice(start);
      const release = 'clone.Release()';
      body = replace(
        body,
        release,
        `${release}\n\tgeometrySpare, overlapSpare := len(g.spareGraphStates), len(g.spareOverlapSets)`
      );
      const end = 'require.Same(t, set, txn.PriorGraphState.existingOverlaps)';
      body = replace(body, end, end + '\n\tobserveReleasedClone(g, geometrySpare, overlapSpare)');
      return text.slice(0, start) + body;
    },
    'existing_overlaps_test.go'(text) {
      const name = 'func TestReleasedTransactionStorageIsReusedExactly(';
      const start = text.indexOf(name);
      assert(start >= 0, name);
      const rollback = 'txn.Rollback()';
      const body = replace(
        text.slice(start),
        rollback,
        'observeReleasedTransaction(seed, round, guard.Used(), state)\n\t\t\t' + rollback
      );
      return text.slice(0, start) + body;
    },
  },
});

const native = [
  'source_released_geometry_clone_keeps_the_source_overlap_set',
  'source_released_transaction_reuses_snapshot_and_overlap_storage',
].flatMap((name) =>
  execFileSync(resolve(nativeTests), [name, '--nocapture'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 16_000_000,
  }).split('\n')
);

function records(lines) {
  const prefix = 'TALA_SOURCE_TRANSACTION_RELEASE ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = records(source);
assert.equal(expected.length, 601);
const actual = records(native);
assert.equal(actual.length, expected.length);
for (const [i, record] of expected.entries()) {
  assert.deepEqual(actual[i], record, `Transaction release record ${record.slice(0, 3).join('/')}`);
}
console.log(
  'Matched the released clone and 600 recycled transactions against pinned Go, including geometry, overlap pairs and charged work.'
);
