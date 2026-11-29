// Check source SwapStuff and its cancellable trials against the pinned Go stage.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const lines = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-swap-stage-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestPilotSourceSwapStage$',
});
const prefix = 'TALA_SOURCE_SWAP_STAGE ';
const inputs = [];
const byName = new Map();
const rows = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => {
    const { input, ...row } = JSON.parse(line.slice(prefix.length));
    if (!byName.has(input.name)) {
      byName.set(input.name, inputs.length);
      inputs.push(input);
    }
    const fixture = byName.get(input.name);
    assert.deepEqual(input, inputs[fixture], input.name);
    return { ...row, fixture };
  });
const expected = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/swap_nodes/testdata/stage.json',
  import.meta.url
);
assert.deepEqual({ inputs, rows }, JSON.parse(await readFile(expected, 'utf8')));
console.log(
  `Go matched ${rows.length} source swap runs across ${inputs.length} positioned graphs.`
);
