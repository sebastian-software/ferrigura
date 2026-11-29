// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_ROUTING_SNAPSHOT ';
function rows(lines) {
  return lines.flatMap((line) => {
    const index = line.indexOf(prefix);
    return index < 0 ? [] : [JSON.parse(line.slice(index + prefix.length))];
  });
}

const expected = rows(
  await observeSourceTest(checkout, {
    observer: 'trace-source-routing-snapshots-test.go.txt',
    packageName: 'engine',
    testPattern:
      '^(TestPilotEngineRoutingSnapshots|TestEdgeRoutingStage(CopiesRequestedSnapshotWithoutWireEncoding|WithoutSnapshotsClearsStaleSnapshotsAfterFirstSubgraph|WithoutSubgraphCallbackRetainsSnapshots|RestoresSnapshotsAfterPostCallbackCancellation|ReportsCancellationBeforeSnapshot)|TestPipelineRouteSnapshotObserverIsOptIn)$',
  })
);
const output = execFileSync(
  resolve(native),
  ['source_routing_snapshots_match_pinned_go', '--nocapture'],
  {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_ROUTING_SNAPSHOT: '1' },
  }
);
const actual = rows(output.split('\n'));
assert.deepEqual(
  expected.map(({ name }) => name),
  ['nan-caption', 'loop', 'disconnected']
);
assert.deepEqual(
  actual.map(({ name }) => name),
  expected.map(({ name }) => name)
);
for (const [index, row] of expected.entries()) {
  assert.deepEqual(actual[index], row, row.name);
}
console.log(
  `Matched ${expected.reduce((total, { snapshots }) => total + snapshots.length, 0)} real routing snapshots from 3 pinned Go stages.`
);
