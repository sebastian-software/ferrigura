// Check authored neighbor order and trial movements against pinned Go TALA.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-swap-geometry-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^Test(PilotSourceSwapGeometry|PilotSourceSwapNeighbors|NearestSwapCandidatesMatchesSort)$',
});
const positions = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/swap_nodes/testdata/positions.json',
  import.meta.url
);
const prefix = 'TALA_SOURCE_SWAP_POSITION ';
const rows = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.deepEqual(rows, JSON.parse(await readFile(positions, 'utf8')));
assert(observed.includes('TALA_SOURCE_SWAP_NEAREST a0a8f851f9c818d4'));
assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_SWAP_LIMIT ')),
  [
    'TALA_SOURCE_SWAP_LIMIT 0 []',
    'TALA_SOURCE_SWAP_LIMIT 1 [6]',
    'TALA_SOURCE_SWAP_LIMIT 4 [6,7,8,9]',
    'TALA_SOURCE_SWAP_LIMIT 6 [3,6,7,8,9,10]',
    'TALA_SOURCE_SWAP_LIMIT 99 [3,6,7,8,9,10]',
  ]
);
console.log(`Go matched 3000 ordered swap candidate lists and ${rows.length} position trials.`);
