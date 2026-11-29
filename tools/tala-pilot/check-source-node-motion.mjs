// Check movement through the live container, cluster, and sequence maps.
import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const reference = await observeSourceTest(process.argv[2], {
  observer: 'trace-source-node-motion-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^Test(PilotSourceNestedMotion|MoveNodeWithChildrenSupportsFractionalOffsets)$',
});
const prefix = 'TALA_SOURCE_NESTED_MOTION ';
const rows = reference
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.deepEqual(rows, [
  [
    [17.75, -3.25],
    [28, 3.25],
    [38.25, 9.75],
    [48.5, 16.25],
    [58.75, 22.75],
    [69, 29.25],
    [79.25, 35.75],
    [71.75, 45.5],
  ],
]);
console.log('Go matched fractional movement through container and vessel owners.');
