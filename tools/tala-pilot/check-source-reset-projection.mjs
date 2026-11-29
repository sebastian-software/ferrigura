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
  testPattern:
    '^TestResetClusters(PreservesLegacyEdgeCases|BulkFilterBranches|SingleEntryEdgeCases)$',
  sourceHooks: {
    'lifecycle_reset_test.go'(source) {
      source = insert(
        source,
        '\tif !slices.Equal(graph.Nodes, []*layoutgraph.Node{ordinary, nil, keepNilCluster, survivor}) {',
        '\tobserveResetProjection("present legacy objects", graph, []*layoutgraph.Node{ordinary, keepNilCluster, survivor, member, mismatchedMember, vesselA, vesselB, root, nested, nilChildren, emptyChildren}, []*layoutgraph.Node{root, nested, emptyChildren})'
      );
      source = insert(
        source,
        '\t\tif !slices.Equal(graph.Nodes, []*layoutgraph.Node{ordinary, stale}) {',
        '\t\tobserveResetProjection("one retired vessel", graph, []*layoutgraph.Node{ordinary, vessel, stale, root}, []*layoutgraph.Node{root})'
      );
      source = insert(
        source,
        '\t\tif !slices.Equal(graph.Nodes, []*layoutgraph.Node{stale}) || stale.Graph != graph || !stale.IsClusterVessel() {',
        '\t\tobserveResetProjection("no entries", graph, []*layoutgraph.Node{stale}, nil)'
      );
      const scenarios = [
        ['present legacy objects'],
        ['one retired vessel', 'ordinary, vessel, stale, root', 'root'],
        ['zero retired vessels', 'ordinary, member, keep, stale, root', 'root'],
        ['nil value', 'stale', ''],
        ['nil key', 'ordinary, member, keep', ''],
      ];
      let next = 0;
      source = source.replaceAll(/^([\t]+)ResetClusters\(graph\)$/gm, (call, indent) => {
        const [name, nodes, containers] = scenarios[next++];
        const preflight = `${indent}observeResetPreflight(t, "${name}", graph)`;
        if (nodes === undefined) return `${preflight}\n${call}`;
        const keys = `[]*layoutgraph.Node{${containers}}`;
        const capture = `${indent}beforeReset := captureResetBacking(graph, ${keys})`;
        const observe = `${indent}observeRawReset("${name}", graph, []*layoutgraph.Node{${nodes}}, ${keys}, beforeReset)`;
        return [preflight, capture, call, observe].join('\n');
      });
      assert.equal(next, scenarios.length);
      return source;
    },
  },
});

const native = [
  'source_reset_clusters_matches_the_present_legacy_objects',
  'source_reset_clusters_preserves_order_when_one_vessel_is_retired',
  'source_reset_clusters_without_entries_preserves_a_stale_marker',
  'source_reset_clusters_legacy_bulk_filter_branches',
  'source_reset_clusters_legacy_single_entry_edge_cases',
].flatMap((test) =>
  execFileSync(resolve(nativeTests), [test, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 1_000_000,
  }).split('\n')
);

function observations(lines, prefix = 'TALA_SOURCE_RESET_PROJECTION ') {
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = observations(go);
assert.equal(expected.length, 3);
assert.deepEqual(observations(native), expected);
assert.deepEqual(observations(go, 'TALA_SOURCE_RESET_PREFLIGHT '), [
  ['present legacy objects', 'graph node at index 2 is nil'],
  ['one retired vessel', 'TALA engine topology contains nil cluster record'],
  ['zero retired vessels', 'graph node at index 1 is nil'],
  ['nil value', 'TALA engine topology contains nil cluster record'],
  ['nil key', 'TALA engine topology contains nil cluster vessel key'],
]);
const raw = observations(go, 'TALA_SOURCE_RESET_RAW ');
assert.equal(raw.length, 4);
assert.deepEqual(observations(native, 'TALA_SOURCE_RESET_RAW '), raw);
console.log(
  'Matched 3 ResetClusters projections, 4 complete raw cases and 5 Go structural preflight refusals.'
);
