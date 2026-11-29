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
const records = (await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-resources-test.go.txt',
  packageName: 'routing',
  testPattern: '^(TestPilotOVGResourceOperations|TestDefaultOVGBuildLimitsPreserveResourceCaps|TestOVGIntersectionLimitRejectsBeforeCartesianWork|TestOVGRequiredGuardCancellationPrecedesResourceChecks|TestOVGWorkLimitRejectsBeforeCartesianWork|TestOVGNodeAndEdgeLimitsBoundActualConstruction|TestOVGContextConstructorCanceledBeforeWork|TestOVGFullBuilder(WorkLimitStopsMidConstruction|CancellationAfterDerivedNodeAllocation)|TestCheckedOVGEdgeCapacityIs386Safe|TestOVGIntersectionsCanceledDuringCartesianProduct|TestOVGBoundarySweepCanceledAfterFirstAddition|TestOVGTunnelSweepCanceledAfterFirstConnection|TestTunnelRangesCanceledDuringNodeSweep|TestOVGConnectSweepCanceledAfterFirstConnection|TestOVGContainerMappingCanceledAfterFirstNode|TestOVGNearPortSearchCanceledDuringBFS|TestHierarchyCancellationRestoresMirroredNodes|TestOVGTunnelWorkLimitStopsAfterDerivedNodeAllocation|TestRouteEdgesPropagatesOVGConstructionCancellation)$',
})).filter((line) => line.startsWith(prefix));
assert.equal(records.length, 1);
const cases = JSON.parse(records[0].slice(prefix.length));
assert.equal(cases.length, 22);
const directory = mkdtempSync(join(tmpdir(), 'tala-source-ovg-resources-'));
try {
  const input = join(directory, 'cases.json');
  writeFileSync(input, JSON.stringify(cases));
  if (process.env.TALA_OVG_RESOURCE_RECEIPT) writeFileSync(process.env.TALA_OVG_RESOURCE_RECEIPT, JSON.stringify(cases));
  const output = execFileSync(resolve(nativeTests), ['source_ovg_resource_operations_match_pinned_go', '--nocapture'], {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_OVG_RESOURCE_CASES: input },
  });
  assert.match(output, /verified Go visibility graph resource boundaries/);
} finally {
  rmSync(directory, { recursive: true, force: true });
}
console.log(`Matched ${cases.length} pinned Go visibility graph resource boundaries.`);
