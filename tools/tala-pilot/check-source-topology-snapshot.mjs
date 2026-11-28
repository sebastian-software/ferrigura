// Pins the native snapshot fixtures to work counts observed in unmodified Go functions.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const observations = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-topology-snapshot-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestPilotSourceTopologySnapshot$',
});
const expected = [];
for (const [capacity, total, capture, charge] of [
  [5, 147, [64, 128, 147, 147], [64, 147, 147, 147]],
  [520, 662, [64, 128, 192, 256, 320, 384, 448, 512, 576, 640, 662, 662], [64, 662, 662, 662]],
]) {
  expected.push(`TALA_SOURCE_SNAPSHOT capacity=${capacity} units=${total} checked=${total + 2}`);
  for (const [bulk, polls] of [
    [false, capture],
    [true, charge],
  ]) {
    polls.forEach((units, index) => {
      expected.push(
        `TALA_SOURCE_SNAPSHOT_POLL capacity=${capacity} charge=${bulk} poll=${index + 2} units=${units}`
      );
    });
  }
  if (capacity === 5) expected.push('TALA_SOURCE_SNAPSHOT_ROLLBACK exact');
}
assert.deepEqual(
  observations.filter((line) => line.startsWith('TALA_SOURCE_SNAPSHOT')),
  expected
);
console.log('Go matched the snapshot fixtures at 813 work limits and 24 cancellation polls.');
