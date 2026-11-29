// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-topology-snapshot-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestChargeTopologySnapshotMatchesCapture$',
  sourceHooks: {
    'charge_snapshot_test.go'(source) {
      const start = 'for limit := int64(0); limit <= total+1; limit++ {';
      const end = '\n\t\t}\n\t}\n}';
      assert.equal(source.split(start).length, 2);
      assert(source.endsWith(end + '\n'));
      source = source.replace(start, 'checks := make([][]any, 0, total+2)\n\t\t' + start);
      return (
        source.slice(0, source.lastIndexOf(end)) +
        `
      var trackedResult any
      if wantErr == nil { trackedResult = tracked }
      checks = append(checks, []any{got.Used(), trackedResult})
    }
    observeTopologyCharge(iteration, total, probe.ID, checks)
  }
}
`
      );
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['snapshot::charge_tests', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');

function observations(lines) {
  const prefix = 'TALA_TOPOLOGY_CHARGE ';
  let next = 0;
  return lines.flatMap((line) => {
    const start = line.indexOf(prefix);
    if (start < 0) return [];
    const [index, total, probe, work] = JSON.parse(line.slice(start + prefix.length));
    assert.equal(index, next++);
    assert.equal(work.length, total + 2);
    return [{ total, probe, work }];
  });
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.length, 200);
assert.equal(actual.length, expected.length);
for (const [index, observed] of actual.entries()) {
  assert.deepEqual(observed, expected[index], `topology history ${index}`);
}
const limits = expected.reduce((count, history) => count + history.work.length, 0);
console.log(
  `Matched ${limits} capture and charge work limits across all ${expected.length} pinned topology histories.`
);
