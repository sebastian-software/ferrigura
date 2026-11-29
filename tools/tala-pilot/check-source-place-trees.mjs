// Check the source tree placement geometry and guard against the same snapshots as the Rust stage.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const lines = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-place-trees-test.go.txt',
  packageName: 'trees',
  testPattern:
    '^Test(PilotSourceWholePlace|PilotSourceOriginalPlaceTreeBudget|PlaceTreesAggregateWorkLimitRollsBackEarlierPlacement|PlaceTreesCancellationInside(Label|Layout)KernelRestoresExactWholeCall|PlaceTreesErrorAfterPartialReconnectRestoresExactTopology|PlaceTreesOneUnitOverLimitFailsAtomically|PlaceTreesPanicInsideLayoutKernelRestoresExactWholeCall|PlaceTreesRepresentativeHostileLimitFailureIsAtomic)$',
});
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_trees/testdata/place.json',
  import.meta.url
);
const prefix = 'TALA_SOURCE_TREE_WHOLE ';
const percentage = new DataView(new ArrayBuffer(8));
const observed = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => {
    const [name, work, nodes, edges, bodies, labels] = JSON.parse(line.slice(prefix.length));
    return [
      name,
      work,
      nodes,
      edges,
      bodies.map(([x, y, width, height, direction]) => [x, y, width, height, direction || null]),
      labels.map(([edge, anchor, position]) => {
        percentage.setFloat64(0, position);
        return [edge, anchor, percentage.getBigUint64(0).toString()];
      }),
    ];
  });
assert.deepEqual(observed, JSON.parse(await readFile(fixture, 'utf8')));
assert(lines.includes('TALA_SOURCE_ORIGINAL_PLACE_EXACT 16407'));
console.log(
  `Go matched ${observed.length} complete source tree placements and the original exact work boundary.`
);
