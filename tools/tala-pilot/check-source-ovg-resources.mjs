// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_OVG_RESOURCES ';
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-resources-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^(TestPilotOVGResourceOperations|TestDefaultOVGBuildLimitsPreserveResourceCaps|TestOVGIntersectionLimitRejectsBeforeCartesianWork|TestOVGRequiredGuardCancellationPrecedesResourceChecks|TestOVGWorkLimitRejectsBeforeCartesianWork|TestOVGNodeAndEdgeLimitsBoundActualConstruction|TestOVGContextConstructorCanceledBeforeWork|TestOVGFullBuilder(WorkLimitStopsMidConstruction|CancellationAfterDerivedNodeAllocation)|TestCheckedOVGEdgeCapacityIs386Safe|TestOVGIntersectionsCanceledDuringCartesianProduct|TestOVGBoundarySweepCanceledAfterFirstAddition|TestOVGTunnelSweepCanceledAfterFirstConnection|TestTunnelRangesCanceledDuringNodeSweep|TestOVGConnectSweepCanceledAfterFirstConnection|TestOVGContainerMappingCanceledAfterFirstNode|TestOVGNearPortSearchCanceledDuringBFS|TestHierarchyCancellationRestoresMirroredNodes|TestOVGTunnelWorkLimitStopsAfterDerivedNodeAllocation|TestRouteEdgesPropagatesOVGConstructionCancellation|TestOVGBuildGuardBatchedStageMatchesPerStep|TestOVGBuildGuardBatchesAgainstCurrentStageRoom|TestAddEdge)$',
  sourceHooks: {
    'ovg_node_test.go': (source) => {
      const add = 'n1.addEdge(e)';
      assert.equal(source.split(add).length, 2);
      return source.replace(add, add + '\n\tobserveSourceOVGNodeAddEdge(n1, n2, e)');
    },
    'ovg_resource_stage_test.go': (source) => {
      const seed = 'random := rand.New(rand.NewSource(7))';
      const start = 'stageUsed := uint64(random.Intn(int(stageLimit) + 1))';
      const observed = '\t\t\tif gotErr != nil {\n\t\t\t\tbreak';
      for (const anchor of [seed, start, observed]) assert.equal(source.split(anchor).length, 2);
      const traced = source
        .replace(seed, seed + '\n\tdigest, count := uint64(14695981039346656037), 0')
        .replace(
          start,
          start + '\n\t\thashSourceOVGStageWork(&digest, stageLimit, ownLimit, stageUsed)'
        )
        .replace(
          observed,
          `          isBulk := uint64(0)
          if bulk { isBulk = 1 }
          hashSourceOVGStageWork(&digest, isBulk, amount, sourceOVGStageError(gotErr), batched.work, batchedStage.used+batched.pending)
          count++
          ${observed}`
        );
      const end = traced.lastIndexOf('\n\t}\n}');
      assert(end >= 0);
      return (
        traced.slice(0, end) +
        '\n\t\thashSourceOVGStageWork(&digest, batchedStage.used)' +
        '\n\t}\n\tobserveSourceOVGStageDigest("batched", count, digest)\n}' +
        traced.slice(end + 5)
      );
    },
    'ovg_stage_room_test.go': (source) => {
      const run = '\tfor _, c := range cases {';
      const want = 'want := run("literal", c.between, c.steps)';
      for (const anchor of [run, want]) assert.equal(source.split(anchor).length, 2);
      const traced = source
        .replace(run, '\tdigest := uint64(14695981039346656037)\n' + run)
        .replace(
          want,
          `${want}
          hashSourceOVGStageWork(&digest, uint64(len(c.between)), uint64(c.steps))
          hashSourceOVGStageWork(&digest, c.between...)
          failed := uint64(0)
          if want.err != "" { failed = 1 }
          hashSourceOVGStageWork(&digest, failed, want.stageUsed, want.work)`
        );
      const end = traced.lastIndexOf('\n}');
      return (
        traced.slice(0, end) +
        '\n\tobserveSourceOVGStageDigest("room", len(cases), digest)' +
        traced.slice(end)
      );
    },
  },
});
assert.deepEqual(
  source.filter((line) => line.startsWith('TALA_SOURCE_ONE_SIDED_OVG_ADJACENCY ')),
  ['TALA_SOURCE_ONE_SIDED_OVG_ADJACENCY from=1 to=0 neighbor=true fromCapacity=4 toCapacity=0']
);
const stagePrefix = 'TALA_SOURCE_OVG_STAGE_WORK ';
const stageReceipts = (lines) =>
  lines
    .map((line) =>
      !line.includes(stagePrefix)
        ? null
        : line.slice(line.indexOf(stagePrefix) + stagePrefix.length)
    )
    .filter(Boolean)
    .sort();
const stage = stageReceipts(source);
assert.equal(stage.length, 2);
if (process.env.TALA_OVG_STAGE_RECEIPT)
  writeFileSync(process.env.TALA_OVG_STAGE_RECEIPT, JSON.stringify(stage));

const records = source.filter((line) => line.startsWith(prefix));
assert.equal(records.length, 1);
const cases = JSON.parse(records[0].slice(prefix.length));
assert.equal(cases.length, 22);
const directory = mkdtempSync(join(tmpdir(), 'tala-source-ovg-resources-'));
try {
  const input = join(directory, 'cases.json');
  writeFileSync(input, JSON.stringify(cases));
  if (process.env.TALA_OVG_RESOURCE_RECEIPT)
    writeFileSync(process.env.TALA_OVG_RESOURCE_RECEIPT, JSON.stringify(cases));
  const output = execFileSync(
    resolve(nativeTests),
    [
      'source_ovg_resource_operations_match_pinned_go',
      'source_ovg_batched_stage_matches_per_step',
      'source_ovg_node_add_edge_appends_only_to_the_receiving_endpoint',
      'source_ovg_batches_against_current_stage_room',
      '--nocapture',
      '--include-ignored',
      '--test-threads=1',
    ],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_OVG_RESOURCE_CASES: input },
    }
  );
  assert.match(output, /verified Go visibility graph resource boundaries/);
  assert.match(output, /source_ovg_node_add_edge_appends_only_to_the_receiving_endpoint \.\.\. ok/);
  assert.deepEqual(stageReceipts(output.split('\n')), stage);
} finally {
  rmSync(directory, { recursive: true, force: true });
}
console.log(`Matched ${cases.length} pinned Go visibility graph resource boundaries.`);
