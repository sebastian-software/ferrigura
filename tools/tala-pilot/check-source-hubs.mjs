// Pins the native hub fixtures to spoke order and cancellation observed in Go.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-hubs-test.go.txt',
  packageName: 'proximity',
  testPattern: '^TestPilotSourceHubs(OwningContainerAndIncidence|WorkSchedule)$',
});
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_HUBS ')),
  [
    'TALA_SOURCE_HUBS incidence=[[1 [3 2]] [4 [5]]] peer=[[3 [2]]]',
    'TALA_SOURCE_HUBS raw=[[5 [6]]]',
    'TALA_SOURCE_HUBS cluster=[[3 [4]] [5 [6]]]',
    'TALA_SOURCE_HUBS sequence=[[3 [4]] [5 [6]]]',
    'TALA_SOURCE_HUBS inactive-cluster=[[3 [4]] [5 [6]]]',
    'TALA_SOURCE_HUBS cluster-before-sequence=[[5 [6]]]',
    'TALA_SOURCE_HUBS inactive-sequence=[[5 [6]]]',
  ]
);
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_HUBS_POLL ')),
  [
    [147, false],
    [144, true],
    [145, true],
    [146, true],
    [147, true],
    [147, false],
  ].map(
    ([polls, cancelled], extra) =>
      `TALA_SOURCE_HUBS_POLL preflight=143 extra=${extra} polls=${polls} cancelled=${cancelled}`
  )
);
console.log('Go matched all seven ordered hub fixtures and six cancellation schedules.');
