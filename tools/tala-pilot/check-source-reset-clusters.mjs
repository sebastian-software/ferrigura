// Verifies source cluster retirement and shared container storage in Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-reset-clusters-test.go.txt',
  packageName: 'grouping',
  testPattern:
    '^(TestPilotSourceResetClusters|TestPilotSourceResetClustersRelayout|TestResetClustersMatchesLegacyRelayoutState)$',
});
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_CLUSTER_RESET ')),
  [1, 2, 10, 100].map(
    (count) =>
      `TALA_SOURCE_CLUSTER_RESET count=${count} survivors=${count * 2 + 1} edges=${count * 2} shared=true`
  )
);
console.log('Go matched all four cluster-retirement and shared-storage fixtures.');

const prefix = 'TALA_SOURCE_CLUSTER_RELAYOUT ';
const expected = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(expected.length, 4);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-reset-clusters-relayout'], {
    encoding: 'utf8',
    timeout: 20_000,
    maxBuffer: 12_000_000,
  })
);
assert.deepEqual(actual, expected);
console.log(
  'Four native cluster relayouts preserve the pinned Go graph bytes and retired vessels.'
);
