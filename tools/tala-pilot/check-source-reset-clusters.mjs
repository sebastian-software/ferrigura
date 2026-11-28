// Verifies source cluster retirement and shared container storage in Go.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-reset-clusters-test.go.txt',
  packageName: 'grouping',
  testPattern: '^TestPilotSourceResetClusters$',
});
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_CLUSTER_RESET ')),
  [1, 2, 10, 100].map(
    (count) =>
      `TALA_SOURCE_CLUSTER_RESET count=${count} survivors=${count * 2 + 1} edges=${count * 2} shared=true`
  )
);
console.log('Go matched all four cluster-retirement and shared-storage fixtures.');
