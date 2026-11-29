// Compare source fixed-origin search geometry and the next PRNG draw.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const observed = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-sizeless-fixed-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestPilotFixedSizelessSearch$',
});
const prefix = 'TALA_SOURCE_FIXED_SIZELESS ';
const traces = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const fixtures = new URL(
  '../../crates/ferrigura-tala/src/sizeless/fixed-search.json',
  import.meta.url
);
assert.equal(traces.length, 4);
assert.deepEqual(traces, JSON.parse(await readFile(fixtures, 'utf8')));
console.log(`Matched ${traces.length} pinned fixed-origin sizeless searches and random streams.`);
