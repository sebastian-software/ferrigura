// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and native test executable.');
const prefix = 'TALA_SOURCE_ABDUCTION_POOL ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-abduction-pool-test.go.txt',
  packageName: 'placement',
  testPattern: '^(TestPooledEdgeAbductionBoolsAreBounded|TestPilotSourceAbductionPoolAdjacency)$',
  sourceHooks: {
    'pool_bounds_test.go': (code) => {
      const anchors = [
        [
          'returnEdgeAbductionBools(scratch)',
          'pilotAbductionPoolRequest(len(scratch.values))\n\treturnEdgeAbductionBools(scratch)',
        ],
        [
          'if edgeAbductionBoolScratchPool.Get() == scratch {',
          'found := edgeAbductionBoolScratchPool.Get() == scratch\n\t\tpilotAbductionPoolRetained(found)\n\t\tif found {',
        ],
      ];
      for (const [anchor, replacement] of anchors) {
        assert.equal(code.split(anchor).length, 2, anchor);
        code = code.replace(anchor, replacement);
      }
      return code;
    },
  },
});
assert(source.some((line) => line.startsWith('--- PASS: TestPooledEdgeAbductionBoolsAreBounded ')));
const native = [
  'source_edge_abduction_flags_refuse_oversized_retention',
  'source_optimizer_clears_reused_abduction_flags_after_success_and_budget_failure',
].flatMap((test) => {
  const output = execFileSync(resolve(nativeTests), [test, '--nocapture'], {
    encoding: 'utf8',
    timeout: 60_000,
  });
  assert.match(output, /test result: ok\. 1 passed;/);
  return receipts(output.split('\n'));
});
const expected = receipts(source);
assert.equal(expected.length, 8);
const isAdjacency = (record) => record.startsWith('adjacent ');
assert.deepEqual(native.filter(isAdjacency), expected.filter(isAdjacency));
assert.deepEqual(
  native.filter((row) => !isAdjacency(row)),
  expected.filter((row) => !isAdjacency(row))
);
console.log('Matched Go and Rust on the oversized abduction buffer and reused adjacency flags.');
