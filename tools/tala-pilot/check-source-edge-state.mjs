// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(source, original, replacement) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, replacement);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-edge-state-test.go.txt',
  packageName: 'layoutgraph',
  testPattern:
    '^Test(IsTargetedToSourceArrowEndpoint|EquivalentStylesClassifiesEveryOwnedStyleField|EntityIDHasArchitectureIndependentWidth|FixedLabelAndIconPositions)$',
  sourceHooks: {
    'edge_test.go'(source) {
      source = replace(
        source,
        'if !edge.isTargetedTo(from) {',
        'observeEdgeState("source arrow endpoint", [3]bool{edge.isTargetedTo(from), edge.isTargetedTo(to), edge.isTargetedTo(other)})\n\tif !edge.isTargetedTo(from) {'
      );
      source = replace(
        source,
        'if got := left.EquivalentStyles(right); got == affectsRouting {',
        'different := left.EquivalentStyles(right)\n\t\tif got := different; got == affectsRouting {'
      );
      return replace(
        source,
        'if !left.EquivalentStyles(right) {',
        'observeEdgeStyleState(field.Name, different, left.EquivalentStyles(right))\n\t\tif !left.EquivalentStyles(right) {'
      );
    },
    'state_test.go'(source) {
      source = replace(
        source,
        'var id EntityID',
        'var id EntityID\n\tobserveEdgeState("entity ID width", [2]uintptr{unsafe.Sizeof(Node{}.ID), unsafe.Sizeof(Edge{}.ID)})'
      );
      source = replace(
        source,
        'if label.PositionFixed() {',
        'labelBefore := label.PositionFixed()\n\tif label.PositionFixed() {'
      );
      source = replace(
        source,
        'if icon.PositionFixed() {',
        'iconBefore := icon.PositionFixed()\n\tif icon.PositionFixed() {'
      );
      return replace(
        source,
        'icon.FixPosition()',
        'icon.FixPosition()\n\tobserveEdgeState("fixed decoration positions", [4]bool{labelBefore, label.PositionFixed(), iconBefore, icon.PositionFixed()})'
      );
    },
  },
});

const rust = [
  'source_edge_targets_only_the_source_arrow_endpoint',
  'source_edge_routing_styles_classify_every_owned_scalar',
  'source_node_and_edge_ids_have_architecture_independent_width',
  'source_label_and_icon_positions_start_unfixed_and_can_be_fixed',
].flatMap((filter) =>
  execFileSync(resolve(nativeTests), [filter, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 1_000_000,
  }).split('\n')
);

function observations(lines) {
  const prefix = 'TALA_LAYOUTGRAPH_EDGE_STATE ';
  const result = new Map();
  for (const line of lines) {
    const start = line.indexOf(prefix);
    if (start < 0) continue;
    const [name, value] = JSON.parse(line.slice(start + prefix.length));
    assert(!result.has(name), name);
    result.set(name, value);
  }
  return result;
}

const expected = observations(go);
assert.equal(expected.size, 23);
assert.deepEqual(observations(rust), expected);
console.log(
  'Matched source-only arrow targeting, all 20 style fields, entity ID widths, and decoration position locks against pinned Go.'
);
