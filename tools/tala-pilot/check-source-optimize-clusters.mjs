// Compare full OptimizeClusters receipts from the pinned Go production stage.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const lines = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-optimize-clusters-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^Test(PilotSourceClusterAlignmentMoves|PilotSourceOptimizeClusters|OptimizeClusters.*|FlipClustersGapReduce)$',
});
const prefix = 'TALA_SOURCE_OPTIMIZE_CLUSTERS ';
const observed = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const expected = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/cluster_optimization/stage/fixtures.json',
  import.meta.url
);
assert.deepEqual(observed, JSON.parse(await readFile(expected, 'utf8')));
console.log(`Go reproduced ${observed.length} full OptimizeClusters receipts.`);
const alignPrefix = 'TALA_SOURCE_CLUSTER_ALIGN ';
const moves = lines
  .filter((line) => line.startsWith(alignPrefix))
  .map((line) => JSON.parse(line.slice(alignPrefix.length)));
const alignFixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/cluster_optimization/stage/alignment.json',
  import.meta.url
);
assert.deepEqual(moves, JSON.parse(await readFile(alignFixture, 'utf8')));
console.log(`Go reproduced ${moves.length} raw alignment moves across both axes.`);
