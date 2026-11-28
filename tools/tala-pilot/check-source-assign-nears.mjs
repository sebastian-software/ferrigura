// Pins the native near assignment fixtures to the Go work and rollback schedule.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-assign-nears-test.go.txt',
  packageName: 'proximity',
  testPattern: '^TestPilotSourceAssignNearsWork$',
});
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_NEARS_WORK ')),
  [
    ['direct', 10],
    ['wide', 266],
    ['nested', 29],
  ].map(
    ([scope, minimum]) =>
      `TALA_SOURCE_NEARS_WORK scope=${scope} minimum=${minimum} checked=${minimum + 2}`
  )
);
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_NEARS_POLL ')),
  [
    'TALA_SOURCE_NEARS_POLL at=0 polls=4 first=true second=true final=1/1 cancelled=false',
    'TALA_SOURCE_NEARS_POLL at=1 polls=1 first=false second=false final=0/0 cancelled=true',
    'TALA_SOURCE_NEARS_POLL at=2 polls=2 first=false second=false final=0/0 cancelled=true',
    'TALA_SOURCE_NEARS_POLL at=3 polls=3 first=true second=false final=0/0 cancelled=true',
    'TALA_SOURCE_NEARS_POLL at=4 polls=4 first=true second=true final=0/0 cancelled=true',
    'TALA_SOURCE_NEARS_POLL at=5 polls=4 first=true second=true final=1/1 cancelled=false',
  ]
);
console.log('Go matched three near-assignment work cohorts and six cancellation schedules.');
