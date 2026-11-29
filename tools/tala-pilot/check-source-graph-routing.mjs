// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const checkpoint = '\t\t\tsubgraph.ComputeCellSize()';
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-graph-routing-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestPilotSourceGraphRouting$',
  sourceHooks: {
    'graph_stage.go': (source) => {
      assert.equal(source.split(checkpoint).length, 2);
      return source.replace(checkpoint, `${checkpoint}\n\t\t\tobservePilotRoutingComponent(ctx, subgraph, nodesInBoundingBox)`);
    },
  },
});
const prefix = 'TALA_SOURCE_GRAPH_ROUTING ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 8);
const actual = JSON.parse(execFileSync(resolve(rust), ['--source-graph-routing'], {
  input: JSON.stringify(cases.map(({ input }) => input)),
  encoding: 'utf8',
  timeout: 20_000,
}));
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log('Matched 8 source routing component and completion checkpoints before OVG construction.');
