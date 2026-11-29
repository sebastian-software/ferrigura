// Check live source view crossings and the inputs to the pinned scorer cache.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const arch = process.env.GOARCH ?? (process.arch === 'x64' ? 'amd64' : process.arch);
assert(['amd64', 'arm64'].includes(arch));
const oracle = new URL(
  `../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/testdata/${arch}.json`,
  import.meta.url
);
const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-placement-scoring-test.go.txt',
  packageName: 'placementcost',
  testPattern:
    '^Test(PilotSourcePlacementScor(eState|ingGeometry)|PilotSourcePrepareNodeEdgeLength|PilotSourceSizelessEdgeLength|PilotSourceColumnCrossings|PilotSourceEndpointCaptionByteLength|PilotSourcePositionedNodeEdgeLength|PilotSourcePositionedEdgeLength|ColumnCrossingCostCanceledDuringPairScan|CountLabeledEdgePairsMatchesMapCount|PlacementEdgeLengthStateMatchesHashFNV|GraphEdgeCrossings.*)$',
});
const records = (name) => {
  const prefix = `TALA_SOURCE_SCORE_${name} `;
  return observed
    .filter((line) => line.startsWith(prefix))
    .map((line) => line.slice(prefix.length));
};
const state = records('STATE');
const geometry = records('GEOMETRY').map((line) => JSON.parse(line));
assert.deepEqual({ state, geometry }, JSON.parse(await readFile(oracle, 'utf8')));
const preparation = records('PREPARE').map((line) => JSON.parse(line));
const prepared = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/prepare/fixtures.json',
  import.meta.url
);
assert.deepEqual(preparation, JSON.parse(await readFile(prepared, 'utf8')));
const sizeless = records('SIZELESS').map((line) => JSON.parse(line));
const sizelessFixture = new URL(
  `../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/sizeless/${arch}.json`,
  import.meta.url
);
assert.deepEqual(sizeless, JSON.parse(await readFile(sizelessFixture, 'utf8')));
const columns = records('COLUMNS').map((line) => JSON.parse(line));
const columnsFixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/columns/fixtures.json',
  import.meta.url
);
assert.deepEqual(columns, JSON.parse(await readFile(columnsFixture, 'utf8')));
const terminalText = records('TERMINAL_TEXT').map((line) => JSON.parse(line));
const terminalFixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/testdata/terminal-text.json',
  import.meta.url
);
assert.deepEqual(terminalText, JSON.parse(await readFile(terminalFixture, 'utf8')));
const positioned = records('POSITIONED').map((line) => JSON.parse(line));
const positionedFixture = new URL(
  `../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/positioned/${arch}.json`,
  import.meta.url
);
assert.deepEqual(positioned, JSON.parse(await readFile(positionedFixture, 'utf8')));
const graph = records('GRAPH').map((line) => JSON.parse(line));
const graphFixture = new URL(
  `../../crates/ferrigura-tala/src/layout_graph/source_views/scoring/testdata/graph-${arch}.json`,
  import.meta.url
);
assert.deepEqual(graph, JSON.parse(await readFile(graphFixture, 'utf8')));
console.log(
  `Go matched ${graph.length} positioned graph costs, including memo state and cancellation.`
);
console.log(`Go matched ${positioned.length} live positioned node costs and cancellation counts.`);
console.log(`Go matched ${terminalText.length} terminal caption byte thresholds.`);
console.log(`Go matched ${columns.length} positioned column-crossing trials.`);
console.log(`Go matched ${sizeless.length} sizeless graph/subset scores and cache sequences.`);
console.log(`Go matched ${preparation.length} exact scoring preparation trials.`);
console.log(
  `Go matched ${state.length} source cache keys and ${geometry.length} graph crossing/cached cost trials.`
);
