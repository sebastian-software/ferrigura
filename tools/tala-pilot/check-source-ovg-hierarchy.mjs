// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust, capture, candidateCapture] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-hierarchy-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^Test(PilotSourceOvgHierarchy|DefaultOVGBuildLimitsPreserveResourceCaps|OVGBuildGuardBatchedStageMatchesPerStep|HierarchyRoutingLanes|OVGCandidateBudgetDoesNotSelectDifferentRoutes)$',
  sourceHooks: {
    'ovg_scopes_test.go': (source) => {
      const call =
        /^\tscopes, err (:=|=) routingHierarchies\(g, newBackgroundOVGBuildGuardForTest\(t\)\)$/gm;
      assert.equal([...source.matchAll(call)].length, 4);
      let phase = 0;
      const traced = source.replace(call, (_, assignment) => {
        phase++;
        return `\tguard ${assignment} newBackgroundOVGBuildGuardForTest(t)
        scopes, err ${assignment} routingHierarchies(g, guard)
        if err == nil { observeNamedHierarchyLanes(t, ${phase}, g, h, scopes, guard) }`;
      });
      const begin = 'nodes, _, err := router.search(ctx, edge)';
      const tight = 'tightNodes, _, err := tightRouter.search(ctx, edge)';
      const truncated = 'limits.intersectionCandidates = guard.candidates - 1';
      for (const anchor of [begin, tight, truncated]) assert.equal(traced.split(anchor).length, 2);
      return traced
        .replace(begin, begin.replace('_,', 'cost,'))
        .replace(tight, tight.replace('_,', 'tightCost,'))
        .replace(
          truncated,
          'observeExactCandidateBudget(t, guard, nodes, tightNodes, [2]float64{cost, tightCost})\n\t' +
            truncated
        );
    },
  },
});
const prefix = 'TALA_SOURCE_OVG_HIERARCHY ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 5);
const namedPrefix = 'TALA_SOURCE_NAMED_OVG_HIERARCHY ';
const named = observed
  .filter((line) => line.startsWith(namedPrefix))
  .map((line) => JSON.parse(line.slice(namedPrefix.length)));
assert.deepEqual(
  named.map(({ phase }) => phase),
  [1, 2, 3, 4]
);
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + named.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/ovg/hierarchy/routing-lanes.json',
    import.meta.url
  );
  assert.deepEqual(named, JSON.parse(await readFile(fixture, 'utf8')));
}
const candidate = observed.filter((line) => line.startsWith('TALA_SOURCE_EXACT_OVG_CANDIDATES '));
assert.equal(candidate.length, 1);
const exact = JSON.parse(candidate[0].slice('TALA_SOURCE_EXACT_OVG_CANDIDATES '.length));
assert.deepEqual(exact.routes[0], exact.routes[1]);
assert.equal(exact.costs[0], exact.costs[1]);
if (candidateCapture) {
  await writeFile(resolve(candidateCapture), JSON.stringify(exact) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/route_component/tests/exact-candidates.json',
    import.meta.url
  );
  assert.deepEqual(exact, JSON.parse(await readFile(fixture, 'utf8')));
}
cases.push(...named);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-routing-hierarchies'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(`Matched ${cases.length} source OVG hierarchy scopes, ranks, and exact work counts.`);
