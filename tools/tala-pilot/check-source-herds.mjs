// Pin herd assignment and shared-record rollback to the source observations.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const [assignment, snapshot] = await Promise.all([
  observeSourceTest(process.argv[2], {
    observer: 'trace-source-assign-herds-test.go.txt',
    packageName: 'proximity',
    testPattern:
      '^Test(PilotSource(AssignHerdsState|HerdAssignmentCopy)|SyncHerdFencesUsesGraphBounds)$',
    sourceHooks: {
      'proximity_test.go': (source) => {
        const call = 'SyncHerdFences(graph)';
        assert.equal(source.split(call).length, 2);
        return source.replace(call, call + '\n\tobserveSourceHerdFences(graph)');
      },
    },
  }),
  observeSourceTest(process.argv[2], {
    observer: 'trace-source-herd-snapshot-test.go.txt',
    packageName: 'layoutgraph',
    testPattern: '^TestPilotSourceHerdSnapshot$',
  }),
]);
assert.deepEqual(
  assignment.filter((line) => line.startsWith('TALA_SOURCE_HERDS_POLL ')),
  Array.from({ length: 13 }, (_, at) => {
    const cancelled = at > 0 && at < 12;
    const polls = cancelled ? at : 11;
    const published = at === 0 || at >= 10;
    const arrangement = cancelled ? 'Column' : 'Row';
    return `TALA_SOURCE_HERDS_POLL at=${at} polls=${polls} published=${published} arrangement=${arrangement} cancelled=${cancelled}`;
  })
);
assert.deepEqual(
  assignment.filter((line) => line.startsWith('TALA_SOURCE_HERDS_PAIR ')),
  [
    'TALA_SOURCE_HERDS_PAIR node=2 side=Right same=1 opposite=0',
    'TALA_SOURCE_HERDS_PAIR node=3 side=Right same=1 opposite=0',
    'TALA_SOURCE_HERDS_PAIR node=4 side=Right same=1 opposite=1',
  ]
);
assert.deepEqual(
  assignment.filter((line) => line.startsWith('TALA_SOURCE_HERD_COPY ')),
  ['TALA_SOURCE_HERD_COPY TopLeft value=7 same=1 separate_identity=true']
);
assert.deepEqual(
  snapshot.filter((line) => line.startsWith('TALA_SOURCE_HERD_SNAPSHOT')),
  [
    'TALA_SOURCE_HERD_SNAPSHOT units=36 checked=38',
    'TALA_SOURCE_HERD_SNAPSHOT_ROLLBACK shared_node_identity=true shared_pair_identity=true',
  ]
);
assert.deepEqual(
  assignment.filter((line) => line.startsWith('TALA_SOURCE_HERD_FENCES ')),
  ['TALA_SOURCE_HERD_FENCES bounds=[20,30,110,90] 1=30 2=110']
);
console.log(
  'Go matched 13 herd assignment schedules, 38 shared-herd snapshot budgets, and both perimeter fences.'
);
