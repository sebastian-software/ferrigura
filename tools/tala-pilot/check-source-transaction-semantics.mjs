// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const transaction = {
  TestIsCandidateRejection(source) {
    source = substitute(
      source,
      'for _, tt := range tests {',
      'observed := make([]bool, 0, len(tests))\n\tfor _, tt := range tests {'
    );
    source = substitute(
      source,
      'require.Equal(t, tt.want, IsCandidateRejection(tt.err))',
      'require.Equal(t, tt.want, IsCandidateRejection(tt.err))\n\t\t\tobserved = append(observed, IsCandidateRejection(tt.err))'
    );
    return atEnd(source, 'observeTransactionSemantics("classification", observed)');
  },
  TestTransactionCommitRollsBackWhenContextCanceledByOperation(source) {
    return atEnd(
      source,
      'observeTransactionSemantics("cancellation", []any{secondCalled, n.TopLeft.X, txn.guard.Used()})'
    );
  },
  TestTransactionRollbackRestoresEdgeGeometryAndTreeOrientation(source) {
    return atEnd(
      source,
      'observeTransactionSemantics("route and orientation", []any{edge.Points, originalFirstElement == &edge.Points[0] && &originalRoute[0] == &edge.Points[0], originalFirstPoint == edge.Points[0], tree.Orientation == geo.Right, txn.guard.Used()})'
    );
  },
  TestTransactionRollbackRestoresTopLeftPointerIdentity(source) {
    return atEnd(
      source,
      'observeTransactionSemantics("position identity", []any{withPosition.TopLeft, originalTopLeft == withPosition.TopLeft, withoutPosition.TopLeft, txn.guard.Used()})'
    );
  },
};
const prefilter = {
  TestPlacementRejectedImpliesCommitRejects(source) {
    source = substitute(
      source,
      'for step := 0; step < 12; step++ {',
      'before := [3]int{trials, rejections, predictions}\n\t\tfor step := 0; step < 12; step++ {'
    );
    source = substitute(
      source,
      'if err != nil {\n\t\t\tcontinue\n\t\t}',
      'if err != nil {\n\t\t\tobserveTransactionHistory(seed, [3]int{})\n\t\t\tcontinue\n\t\t}'
    );
    source = substitute(
      source,
      '\n\t}\n\tt.Logf(',
      '\n\t\tobserveTransactionHistory(seed, [3]int{trials-before[0], rejections-before[1], predictions-before[2]})\n\t}\n\tt.Logf('
    );
    return atEnd(
      source,
      'observeTransactionSemantics("histories", [3]int{trials, rejections, predictions})'
    );
  },
  TestPlacementRejectedSkipsAncestors(source) {
    source = substitute(
      source,
      'if txn.PlacementRejected([]*Node{p1}, []geo.Point{{X: 520, Y: 520}}) {',
      'predicted := txn.PlacementRejected([]*Node{p1}, []geo.Point{{X: 520, Y: 520}})\n\tif predicted {'
    );
    return atEnd(
      source,
      'observeTransactionSemantics("ancestor", []any{predicted, p1.TopLeft, txn.guard.Used()})'
    );
  },
  TestPlacementRejectedFollowsStaleExceptionIndex(source) {
    return atEnd(
      source,
      'observeTransactionSemantics("stale index", []any{predicted, []EntityID{g.Nodes[0].ID, g.Nodes[1].ID, g.Nodes[2].ID, g.Nodes[3].ID}, p1.TopLeft, txn.guard.Used()})'
    );
  },
};

const operationLists = {
  TestTransactionClearDuringCommitKeepsRunningOperations(source) {
    source = substitute(
      source,
      '// The re-armed list commits on its own; Clear outside Commit reuses',
      'pending, firstWork := len(txn.Ops), txn.guard.Used()\n\t\t// The re-armed list commits on its own; Clear outside Commit reuses'
    );
    const end = source.lastIndexOf('\n\t}');
    assert(end >= 0);
    return (
      source.slice(0, end) +
      '\n\t\tname := "clear"\n\t\tif rearm { name = "clear and rearm" }\n\t\tobserveTransactionSemantics(name, []any{ran, pending, addedRan, n.TopLeft, firstWork, txn.guard.Used(), len(txn.Ops)})' +
      source.slice(end)
    );
  },
  TestTransactionClearDuringNestedCommit(source) {
    return atEnd(
      source,
      'observeTransactionSemantics("nested clear", []any{ran, txn.runningOps, len(txn.Ops), txn.guard.Used()})'
    );
  },
};
const staleIndex = {
  TestStaleIndexDoesNotExceptCheckedContainer(source) {
    source = substitute(
      source,
      'if err := txn.Commit(ctx); !errors.Is(err, ErrInvalidCandidate) {',
      'commitErr := txn.Commit(ctx)\n\tif err := commitErr; !errors.Is(err, ErrInvalidCandidate) {'
    );
    return atEnd(
      source,
      'observeTransactionSemantics("stale checked container", []any{errors.Is(commitErr, ErrInvalidCandidate), P.TopLeft.X, txn.guard.Used()})'
    );
  },
};

function substitute(source, oldText, newText) {
  assert(source.includes(oldText), oldText);
  return source.replace(oldText, newText);
}

function atEnd(source, insertion) {
  const close = source.lastIndexOf('\n}');
  assert(close >= 0);
  return source.slice(0, close) + '\n\t' + insertion + source.slice(close);
}

function instrument(hooks) {
  return (source) => {
    for (const [name, hook] of Object.entries(hooks)) {
      const start = source.indexOf(`func ${name}(`);
      assert(start >= 0, name);
      const next = source.indexOf('\nfunc ', start + 1);
      const end = next < 0 ? source.length : next;
      source = source.slice(0, start) + hook(source.slice(start, end)) + source.slice(end);
    }
    return source;
  };
}

const testNames = [
  ...Object.keys(transaction),
  ...Object.keys(prefilter),
  ...Object.keys(operationLists),
  ...Object.keys(staleIndex),
  'TestPilotSourcePlacementTransactionEdgeMetadata',
];
const go = await observeSourceTest(checkout, {
  observer: 'trace-source-transaction-semantics-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: `^(${testNames.join('|')})$`,
  sourceHooks: {
    'transaction_test.go': instrument(transaction),
    'transaction_prefilter_test.go': instrument(prefilter),
    'transaction_clear_test.go': instrument(operationLists),
    'stale_exception_test.go': instrument(staleIndex),
  },
});
const rust = [
  'placement_transaction::semantics_tests',
  'placement_transaction::operations::tests',
].flatMap((filter) =>
  execFileSync(resolve(nativeTests), [filter, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 4_000_000,
  }).split('\n')
);

function observations(lines) {
  const prefix = 'TALA_TX_SEMANTICS ';
  const result = new Map();
  for (const line of lines) {
    const start = line.indexOf(prefix);
    if (start < 0) continue;
    const [name, outcome] = JSON.parse(line.slice(start + prefix.length));
    assert(!result.has(name), name);
    result.set(name, outcome);
  }
  return result;
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.size, 3013);
assert.equal(actual.size, expected.size);
for (const [name, outcome] of expected) {
  assert.deepEqual(actual.get(name), outcome, name);
}
console.log(`Matched ${expected.size} pinned Go transaction and prefilter receipts.`);
