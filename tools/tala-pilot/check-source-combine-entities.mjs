// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function addBefore(source, marker, statement) {
  assert.equal(source.split(marker).length, 2, marker);
  return source.replace(marker, statement + '\n\t' + marker);
}

const go = await Promise.all([
  observeSourceTest(checkout, {
    observer: 'trace-source-combine-entities.go.txt',
    packageName: 'engine',
    testPattern: '^TestCombineSubgraphsPreservesEntities$',
    sourceHooks: {
      'subgraph_integration_test.go'(source) {
        source = addBefore(
          source,
          'combined, err := packing.CombineSubgraphs',
          'observeCombinedEntities("first", first)\n\tobserveCombinedEntities("second", second)'
        );
        return addBefore(
          source,
          'if len(combined.Nodes)',
          'observeCombinedEntities("combined", combined)'
        );
      },
    },
  }),
  observeSourceTest(checkout, {
    observer: 'trace-source-empty-graph-costs.go.txt',
    packageName: 'layoutgraph',
    testPattern: '^TestEmptyGraphCostsAreFinite$',
    sourceHooks: {
      'graph_test.go'(source) {
        return addBefore(
          source,
          'if got := graph.area(); got != 0 {',
          'observeEmptyGraphCosts(graph)'
        );
      },
    },
  }),
]);

function observations(lines) {
  const prefix = 'TALA_SOURCE_COMBINE_ENTITIES ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = observations(go.flat());
const native = [
  'source_combine_preserves_entities_from_two_independent_layouts',
  'source_empty_graph_area_and_non_center_port_cost_are_finite',
].flatMap((test) =>
  execFileSync(resolve(nativeTests), [test, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 1_000_000,
  }).split('\n')
);
assert.equal(expected.length, 4);
assert.deepEqual(observations(native), expected);
console.log(
  'Matched both independent seed layouts, the combined graph, and empty-graph area and non-center port cost against pinned Go.'
);
