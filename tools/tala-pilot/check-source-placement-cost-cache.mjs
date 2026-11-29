// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

const hooks = {
  TestPlacementCostSnapshotRestoresCacheIdentity: `
    first, _ := graph.LookupEdgeLengthCost(1)
    second, _ := graph.LookupEdgeLengthCost(2)
    costs := graph.RoutingCosts()
    observeTransactionSemantics("snapshot", []any{aliasValue, [3]float64{costs.Crossing, costs.Turn, costs.NonCenterPort}, graph.EdgeLengthCacheEntries(), [2]float64{first, second}})
  `,
  TestResetPlacementCostsPreservesCacheModeAndIdentity: `
    costs := graph.RoutingCosts()
    observeTransactionSemantics("reset", []any{aliasValue, [3]float64{costs.Crossing, costs.Turn, costs.NonCenterPort}, graph.edgeLengthCache == nil})
  `,
  TestPublishDeserializedGraphReplacesPlacementCache: `
    costs := graph.RoutingCosts()
    var retained any
    if value, found := graph.LookupEdgeLengthCost(2); found { retained = value }
    observeTransactionSemantics("publish", []any{graph.edgeLengthCache != nil, len(graph.edgeLengthCache), originalCache[1], retained, [3]float64{costs.Crossing, costs.Turn, costs.NonCenterPort}})
  `,
};
const names = Object.keys(hooks);
const go = await observeSourceTest(checkout, {
  observer: 'trace-source-transaction-semantics-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: `^(${names.join('|')})$`,
  sourceHooks: {
    'placement_cost_test.go'(source) {
      for (const [name, observation] of Object.entries(hooks)) {
        const start = source.indexOf(`func ${name}(`);
        assert(start >= 0, name);
        const next = source.indexOf('\nfunc ', start + 1);
        const end = next < 0 ? source.length : next;
        let method = source.slice(start, end);
        if (name !== 'TestPublishDeserializedGraphReplacesPlacementCache') {
          const lookup = name === 'TestPlacementCostSnapshotRestoresCacheIdentity' ? 99 : 2;
          const marker = `if got, ok := graph.LookupEdgeLengthCost(${lookup});`;
          assert.equal(method.split(marker).length, 2, marker);
          method = method.replace(
            marker,
            `aliasValue, aliasFound := graph.LookupEdgeLengthCost(${lookup})\n\tif got, ok := aliasValue, aliasFound;`
          );
        }
        const close = method.lastIndexOf('\n}');
        assert(close >= 0);
        source =
          source.slice(0, start) +
          method.slice(0, close) +
          observation +
          method.slice(close) +
          source.slice(end);
      }
      return source;
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['source_views::cost_cache::tests', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');

function observations(lines, prefix) {
  const result = new Map();
  for (const line of lines) {
    const start = line.indexOf(prefix);
    if (start < 0) continue;
    const [name, observed] = JSON.parse(line.slice(start + prefix.length));
    assert(!result.has(name), name);
    result.set(name, observed);
  }
  return result;
}
const expected = observations(go, 'TALA_TX_SEMANTICS ');
const actual = observations(rust, 'TALA_COST_CACHE ');
assert.equal(expected.size, names.length);
assert.deepEqual(actual, expected);
console.log(`Matched ${expected.size} pinned Go placement-cache ownership receipts.`);
