// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

function after(source, anchor, addition) {
  assert(source.includes(anchor), anchor);
  return source.replace(anchor, anchor + addition);
}

function atEnd(source, addition) {
  const closing = source.lastIndexOf('\n}');
  assert(closing >= 0);
  return source.slice(0, closing) + '\n' + addition + source.slice(closing);
}

const hooks = {
  TestSortNodesByIDPreservesShortSlices(source) {
    const anchor = '\t\t\t\tt.Fatal("short node slice backing array changed")\n\t\t\t}';
    source = after(
      source,
      anchor,
      `
			var first, last any
			if len(test.nodes) == 1 { first = optionalNodeContractID(test.nodes[0]) }
			if cap(test.nodes) > len(test.nodes) { last = optionalNodeContractID(test.nodes[:cap(test.nodes)][cap(test.nodes)-1]) }
			observeSourceNodeContract(test.name, []any{test.nodes == nil, len(test.nodes), cap(test.nodes), first, last})
`
    );
    return atEnd(
      source,
      '\tobserveSourceNodeContract("two nodes", []any{optionalNodeContractID(nodes[0]), optionalNodeContractID(nodes[1])})'
    );
  },
  TestIsMajorityTarget(source) {
    source = after(
      source,
      'g.Edges[0].TargetArrowhead = TriangleArrowhead',
      '\n\tobserved := []bool{a.isMajorityTarget(), b.isMajorityTarget()}'
    );
    source = after(
      source,
      'g.Connect(b, c)',
      '\n\tobserved = append(observed, b.isMajorityTarget(), c.isMajorityTarget())'
    );
    return atEnd(
      source,
      '\tobserveSourceNodeContract("majority target", append(observed, c.isMajorityTarget(), d.isMajorityTarget()))'
    );
  },
  TestSetNumColumns(source) {
    source = after(
      source,
      't.Fatalf("square columns=%d, want 0", n.NumColumns())\n\t}',
      '\n\tsquareColumns := n.NumColumns()'
    );
    return atEnd(
      source,
      '\tobserveSourceNodeContract("columns", []int{squareColumns, n.NumColumns()})'
    );
  },
  TestSetShapeUnknownPreservesShape(source) {
    source = after(source, 'beforeType := n.shapeType', '\n\tbeforeName := n.ShapeType()');
    return atEnd(
      source,
      '\tobserveSourceNodeContract("unknown shape", []string{beforeName, n.ShapeType()})'
    );
  },
  TestHasLeakyEdge(source) {
    source = after(
      source,
      'graph.connectByID(1, 4)',
      '\n\tfirst := []bool{n1.HasLeakyEdge(), n2.HasLeakyEdge(), n3.HasLeakyEdge(), n4.HasLeakyEdge()}'
    );
    return atEnd(
      source,
      '\tobserveSourceNodeContract("leaky edges", [][]bool{first, {n3.HasLeakyEdge(), n5.HasLeakyEdge(), n2.HasLeakyEdge()}})'
    );
  },
};

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-node-contracts-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: `^(${Object.keys(hooks).join('|')})$`,
  sourceHooks: {
    'node_test.go'(source) {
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
  [
    'node_contracts',
    'source_node_majority_target_counts_only_directed_incidence',
    '--nocapture',
    '--test-threads=1',
  ],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
const prefix = 'TALA_NODE_CONTRACT ';
function observations(lines) {
  const cases = lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
  const indexed = new Map(cases);
  assert.equal(indexed.size, cases.length);
  return indexed;
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.size, 9);
assert.deepEqual(actual, expected);
console.log(`Matched ${expected.size} pinned Go node contract observations.`);
