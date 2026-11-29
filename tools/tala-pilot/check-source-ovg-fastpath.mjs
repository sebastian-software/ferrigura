// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_OVG_FASTPATH ';

function addToOriginal(source, name, before, addition) {
  const at = source.indexOf(`func ${name}(`);
  assert(at >= 0, name);
  const next = source.indexOf('\nfunc ', at + 1);
  const end = next >= 0 ? next : source.length;
  const body = source.slice(at, end);
  assert.equal(body.split(before).length, 2, name);
  return source.slice(0, at) + body.replace(before, addition + before) + source.slice(end);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-fastpath-test.go.txt',
  packageName: 'routing',
  testPattern: '^(TestOVGBuildGuardStepNMatchesSteps|TestOVGNearScanMatchesPointNearGraphNode|TestOVGParallelCandidateEvaluationReportsPanics|TestOVGSegmentBoxMatchesPassesThrough)$',
  sourceHooks: {
    'ovg_fastpath_test.go'(source) {
      source = addToOriginal(source, 'TestOVGNearScanMatchesPointNearGraphNode', '\trandom :=', `\tvar digest uint64 = 14695981039346656037
\tvar observed uint64
\tdefer func() { observeOVGFastPathResult("near_scan", observed, digest) }()
`);
      source = addToOriginal(source, 'TestOVGNearScanMatchesPointNearGraphNode', '\t\t\tif got != want', `\t\t\tobserved++
\t\t\tobserveOVGFastPathDigest(&digest, math.Float64bits(point.X), math.Float64bits(point.Y), observeOVGBoolean(got), units)
`);
      source = addToOriginal(source, 'TestOVGParallelCandidateEvaluationReportsPanics', '\tfor i, result := range results {', `\tobserveOVGParallelResults(results)
`);
      source = addToOriginal(source, 'TestOVGSegmentBoxMatchesPassesThrough', '\trandom :=', `\tvar digest uint64 = 14695981039346656037
\tdefer func() { observeOVGFastPathResult("segment_box", 20000, digest) }()
`);
      source = addToOriginal(source, 'TestOVGSegmentBoxMatchesPassesThrough', '\t\tif got, want :=', `\t\tobserveOVGFastPathDigest(&digest, observeOVGBoolean(box.passesThrough(node, p1, p2)))
`);
      const name = 'TestOVGBuildGuardStepNMatchesSteps';
      source = addToOriginal(source, name, '\trandom :=', `\tvar digest uint64 = 14695981039346656037
\tvar observed uint64
\tdefer func() { observeOVGFastPathResult("step_many", observed, digest) }()
`);
      return addToOriginal(source, name, '\t\t\tif gotErr != nil {\n\t\t\t\tbreak', `\t\t\tvar failed, stageUsed uint64
\t\t\tif gotErr != nil { failed = 1 }
\t\t\tif batchedStage != nil { stageUsed = batchedStage.used }
\t\t\tobserved++
\t\t\tobserveOVGFastPathDigest(&digest, uint64(trial), uint64(op), n, failed, batched.work, batched.pending, batched.room, stageUsed)
`);
    },
  },
});
const rust = execFileSync(resolve(nativeTests), ['source_ovg_', '--nocapture'], {
  encoding: 'utf8',
}).split('\n');
const expected = go.filter((line) => line.startsWith(prefix)).sort();
assert.equal(expected.length, 4);
assert.deepEqual(rust.filter((line) => line.startsWith(prefix)).sort(), expected);
console.log(`Matched pinned Go OVG fast-path checkpoints. ${expected.join('; ')}`);
