// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const hooks = {
  TestGraphStateChargesLongDistanceNeighborOnce(source) {
    source = substitute(
      source,
      '_, err = measure(withNeighbor - 1)',
      'capped, err := measure(withNeighbor - 1)'
    );
    return atEnd(
      source,
      '\tobserveTransactionResource("neighbor %d %d %d %d", baseline, withNeighbor, capped, used)'
    );
  },
  TestTransactionSweepMatchesLegacyAllPairs(source) {
    return after(
      source,
      'require.Equal(t, overlapPairIDs(wantExact), overlapPairIDs(gotExact))',
      '\t\t\tobserveTransactionResourceSweep(fmt.Sprintf("seed_%d", seed), guard.Used(), gotNear, gotExact)'
    );
  },
  TestTransactionSweepMatchesLegacyWithDuplicateTopLevelReference(source) {
    return atEnd(
      source,
      '\tobserveTransactionResourceSweep("duplicate", guard.Used(), gotNear, gotExact)'
    );
  },
  TestTransactionSweepReferenceLimitIsAggregate(source) {
    source = after(
      source,
      'require.ErrorContains(t, err, "overlap references exceed limit 39")',
      '\tfailedWork := guard.Used()'
    );
    return atEnd(
      source,
      '\tobserveTransactionResource("cap %d %d %d %d", failedWork, guard.Used(), len(overlapPairIDs(near)), len(overlapPairIDs(exact)))'
    );
  },
  TestTransactionSupportsSparseMaximumNodeCount(source) {
    return atEnd(
      source,
      '\tobserveTransactionResource("sparse %d %d", len(g.Nodes), txn.guard.Used())'
    );
  },
  TestTransactionDeduplicatesClusterAndSequenceMembership(source) {
    return atEnd(
      source,
      '\tobserveTransactionResource("membership %d %d", txn.PriorGraphState.slots.size(), txn.guard.Used())'
    );
  },
  TestTransactionConstructorPreservesCancellationIdentity(source) {
    return atEnd(source, '\tobserveTransactionResource("cancel %d", 0)');
  },
  TestTransactionUpdateStateLimitRollsBackAcceptedMutation(source) {
    source = after(source, 'txn.Clear()', '\tacceptedWork := txn.guard.Used()');
    return atEnd(
      source,
      '\tobserveTransactionResource("update %d %d %g %g %d", acceptedWork, lowLimit.Used(), node.TopLeft.X, node.TopLeft.Y, 1)'
    );
  },
};

function substitute(source, oldText, newText) {
  assert(source.includes(oldText), oldText);
  return source.replace(oldText, newText);
}

function after(source, text, insertion) {
  return substitute(source, text, `${text}\n${insertion}`);
}

function atEnd(source, insertion) {
  const closing = source.lastIndexOf('\n}');
  assert(closing >= 0);
  return source.slice(0, closing) + '\n' + insertion + source.slice(closing);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-transaction-resource-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: `^(${Object.keys(hooks).join('|')})$`,
  sourceHooks: {
    'transaction_resource_test.go'(source) {
      for (const [name, hook] of Object.entries(hooks)) {
        const start = source.indexOf(`func ${name}(`);
        assert(start >= 0, name);
        const next = source.indexOf('\nfunc ', start + 1);
        const end = next < 0 ? source.length : next;
        source = source.slice(0, start) + hook(source.slice(start, end)) + source.slice(end);
      }
      return source;
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['placement_transaction::resource_tests', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
const prefix = 'TALA_TRANSACTION_RESOURCE ';
function observations(lines) {
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => line.slice(line.indexOf(prefix) + prefix.length))
    .sort();
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.length, 257);
assert.equal(actual.length, expected.length);
for (let index = 0; index < expected.length; index++) {
  assert.equal(actual[index], expected[index]);
}
console.log(
  `Matched ${expected.length} pinned Go transaction work, rollback, and overlap receipts.`
);
