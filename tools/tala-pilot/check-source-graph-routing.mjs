// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust, oracle] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const checkpoint = '\t\t\tsubgraph.ComputeCellSize()';
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-graph-routing-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestPilotSourceGraphRouting(Boundary)?$',
  sourceHooks: {
    'graph_stage.go': (source) => {
      assert.equal(source.split(checkpoint).length, 2);
      const validate =
        '\t// Previously completed routes take an early success path below, but still';
      const route =
        'routeEdgesWithResourceGuards(routingCtx, subgraph, nodesInBoundingBox, ovgGuard, maxRouteSearchWorkUnits)';
      assert.equal(source.split(validate).length, 2);
      assert.equal(source.split(route).length, 2);
      return source
        .replace(
          checkpoint,
          `${checkpoint}\n\t\t\tobservePilotRoutingComponent(ctx, subgraph, nodesInBoundingBox)`
        )
        .replace(validate, `\tobservePilotRoutingGuard(ctx, guard)\n\n${validate}`)
        .replace(
          route,
          `observePilotGraphRoute(ctx, subgraph, func() (*OVG, error) { return ${route} })`
        );
    },
  },
});
const prefix = 'TALA_SOURCE_GRAPH_ROUTING ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert(cases.length > 40);
if (oracle) await writeFile(resolve(oracle), `${JSON.stringify(cases)}\n`);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-graph-routing'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
    stdio: ['pipe', 'pipe', 'pipe'],
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(
  `Matched ${cases.length} source routing component, completion, resource and rollback checkpoints.`
);
