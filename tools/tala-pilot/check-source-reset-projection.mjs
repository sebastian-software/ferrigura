// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function insert(source, uniqueMarker, observation) {
  assert.equal(source.split(uniqueMarker).length, 2, uniqueMarker);
  return source.replace(uniqueMarker, observation + '\n' + uniqueMarker);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-reset-projection-test.go.txt',
  packageName: 'grouping',
  testPattern: '^TestResetClusters(PreservesLegacyEdgeCases|BulkFilterBranches|SingleEntryEdgeCases)$',
  sourceHooks: {
    'lifecycle_reset_test.go'(source) {
      source = insert(source,
        '\tif !slices.Equal(graph.Nodes, []*layoutgraph.Node{ordinary, nil, keepNilCluster, survivor}) {',
        '\tobserveResetProjection("present legacy objects", graph, []*layoutgraph.Node{ordinary, keepNilCluster, survivor, member, mismatchedMember, vesselA, vesselB, root, nested, nilChildren, emptyChildren}, []*layoutgraph.Node{root, nested, emptyChildren})');
      return insert(source,
        '\t\tif !slices.Equal(graph.Nodes, []*layoutgraph.Node{ordinary, stale}) {',
        '\t\tobserveResetProjection("one retired vessel", graph, []*layoutgraph.Node{ordinary, vessel, stale, root}, []*layoutgraph.Node{root})');
    },
  },
});

const native = [
  'source_reset_clusters_matches_the_present_legacy_objects',
  'source_reset_clusters_preserves_order_when_one_vessel_is_retired',
].flatMap((test) => execFileSync(
  resolve(nativeTests),
  [test, '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 1_000_000 },
).split('\n'));

function observations(lines) {
  const prefix = 'TALA_SOURCE_RESET_PROJECTION ';
  return lines.filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = observations(go);
assert.equal(expected.length, 2);
assert.deepEqual(observations(native), expected);
console.log('Matched both ResetClusters projections for existing objects against pinned Go. The three original cases also exercise raw nil records or backing state.');
