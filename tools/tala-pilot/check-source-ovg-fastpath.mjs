// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_OVG_FASTPATH ';
const rowPrefix = 'TALA_OVG_FASTPATH_ROW ';

function addToOriginal(source, name, before, addition) {
  return replaceInOriginal(source, name, before, addition + before);
}

function replaceInOriginal(source, name, before, after) {
  const at = source.indexOf(`func ${name}(`);
  assert(at >= 0, name);
  const next = source.indexOf('\nfunc ', at + 1);
  const end = next >= 0 ? next : source.length;
  const body = source.slice(at, end);
  assert.equal(body.split(before).length, 2, name);
  return source.slice(0, at) + body.replace(before, after) + source.slice(end);
}

function observeCountingRows(source) {
  for (const [name, key, repetitions] of [
    ['TestOVGIntersectionCandidatesCountedMatchesStepped', 'intersection', 4],
    ['TestOVGBoundaryConnectionsCountedMatchesStepped', 'boundary', 3],
  ]) {
    source = replaceInOriginal(
      source,
      name,
      `for range ${repetitions} {`,
      `for attempt := range ${repetitions} {`
    );
    source = addToOriginal(
      source,
      name,
      '\t\tfull.compare(',
      `\t\tobserveOVGFastPathRow("${key}", trial, 0, countedErr, full, countedOVG)
`
    );
    // The observer runs with both implementations and the original checks.
    const anchor =
      key === 'intersection'
        ? '\t\t\tpair.compare(t, "limited"'
        : '\t\t\tif (steppedErr == nil) != (countedErr == nil)';
    source = addToOriginal(
      source,
      name,
      anchor,
      `\t\t\tobserveOVGFastPathRow("${key}", trial, attempt+1, countedErr, pair, limitedCounted)
`
    );
  }
  for (const [name, key, compare] of [
    ['TestOVGConnectNodesCountedMatchesStepped', 'connect', 'connectNodes'],
    ['TestOVGEdgesNodesCountedMatchesStepped', 'edge_fill', 'addEdgesNodes'],
  ]) {
    source = addToOriginal(
      source,
      name,
      `\t\t\tpair.compare(t, "${compare}"`,
      `\t\t\tobserveOVGFastPathRow("${key}", trial, attempt, countedErr, pair, counted)
`
    );
  }
  return source;
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-fastpath-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^(TestOVGBuildGuardStepNMatchesSteps|TestOVGNearScanMatchesPointNearGraphNode|TestOVGParallelCandidateEvaluationReportsPanics|TestOVGSegmentBoxMatchesPassesThrough|TestOVGIntersectionCandidatesCountedMatchesStepped|TestOVGBoundaryConnectionsCountedMatchesStepped|TestOVGConnectNodesCountedMatchesStepped|TestOVGEdgesNodesCountedMatchesStepped)$',
  sourceHooks: {
    'ovg_fastpath_test.go'(source) {
      source = observeCountingRows(source);
      source = addToOriginal(
        source,
        'TestOVGNearScanMatchesPointNearGraphNode',
        '\trandom :=',
        `\tvar digest uint64 = 14695981039346656037
\tvar observed uint64
\tdefer func() { observeOVGFastPathResult("near_scan", observed, digest) }()
`
      );
      source = addToOriginal(
        source,
        'TestOVGNearScanMatchesPointNearGraphNode',
        '\t\t\tif got != want',
        `\t\t\tobserved++
\t\t\tobserveOVGFastPathDigest(&digest, math.Float64bits(point.X), math.Float64bits(point.Y), observeOVGBoolean(got), units)
`
      );
      source = addToOriginal(
        source,
        'TestOVGParallelCandidateEvaluationReportsPanics',
        '\tfor i, result := range results {',
        `\tobserveOVGParallelResults(results)
`
      );
      source = addToOriginal(
        source,
        'TestOVGSegmentBoxMatchesPassesThrough',
        '\trandom :=',
        `\tvar digest uint64 = 14695981039346656037
\tdefer func() { observeOVGFastPathResult("segment_box", 20000, digest) }()
`
      );
      source = addToOriginal(
        source,
        'TestOVGSegmentBoxMatchesPassesThrough',
        '\t\tif got, want :=',
        `\t\tobserveOVGFastPathDigest(&digest, observeOVGBoolean(box.passesThrough(node, p1, p2)))
`
      );
      const name = 'TestOVGBuildGuardStepNMatchesSteps';
      source = addToOriginal(
        source,
        name,
        '\trandom :=',
        `\tvar digest uint64 = 14695981039346656037
\tvar observed uint64
\tdefer func() { observeOVGFastPathResult("step_many", observed, digest) }()
`
      );
      return addToOriginal(
        source,
        name,
        '\t\t\tif gotErr != nil {\n\t\t\t\tbreak',
        `\t\t\tvar failed, stageUsed uint64
\t\t\tif gotErr != nil { failed = 1 }
\t\t\tif batchedStage != nil { stageUsed = batchedStage.used }
\t\t\tobserved++
\t\t\tobserveOVGFastPathDigest(&digest, uint64(trial), uint64(op), n, failed, batched.work, batched.pending, batched.room, stageUsed)
`
      );
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['source_ovg_', '--nocapture', '--test-threads=1'],
  {
    encoding: 'utf8',
    maxBuffer: 4 * 1024 * 1024,
    timeout: 60_000,
  }
).split('\n');
const traceLines = (lines, prefix) =>
  lines.flatMap((line) => {
    const start = line.indexOf(prefix);
    return start === -1 ? [] : [line.slice(start)];
  });
const expected = traceLines(go, prefix).sort();
assert.equal(expected.length, 4);
assert.deepEqual(traceLines(rust, prefix).sort(), expected);
function mapRows(records) {
  const rows = traceLines(records, rowPrefix);
  const byKey = new Map(
    rows.map((line) => {
      const row = line.slice(rowPrefix.length);
      return [row.slice(0, row.indexOf(' ')), row];
    })
  );
  assert.equal(byKey.size, rows.length, 'Duplicate OVG case observation.');
  return byKey;
}
const expectedRows = mapRows(go);
const actualRows = mapRows(rust);
if (process.env.TALA_FASTPATH_ROW_REPORT) {
  const { writeFileSync } = await import('node:fs');
  writeFileSync(
    process.env.TALA_FASTPATH_ROW_REPORT,
    JSON.stringify({
      expected: [...expectedRows.values()],
      actual: [...actualRows.values()],
    })
  );
}
assert.equal(expectedRows.size, 2676);
assert.equal(actualRows.size, expectedRows.size);
for (const [key, expected] of expectedRows) {
  assert.equal(actualRows.get(key), expected, key);
}
console.log(`Matched ${expectedRows.size} pinned Go OVG counted sweeps. ${expected.join('; ')}`);
