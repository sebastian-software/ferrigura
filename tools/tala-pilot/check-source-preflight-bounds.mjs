// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(source, original, replacement) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, replacement);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-preflight-bounds-test.go.txt',
  packageName: 'layoutgraph',
  testPattern:
    '^TestEnginePreflight(FindsHiddenOversizedTopologyAndAllowsNilTreeRoot|BoundsCapacityDepthCyclesAndNilRecords)$',
  sourceHooks: {
    'atomicity_p1_test.go'(source) {
      const hidden = 'if err := validateEngineGraph(context.Background(), "test", g); err == nil {';
      source = replace(
        source,
        hidden +
          '\n\t\tt.Fatal("preflight accepted more than 10,000 nodes hidden outside Graph.Nodes")',
        'hiddenErr := validateEngineGraph(context.Background(), "test", g)\n\tobserveSourcePreflightBound("hidden distinct nodes", hiddenErr)\n\tif hiddenErr == nil {\n\t\tt.Fatal("preflight accepted more than 10,000 nodes hidden outside Graph.Nodes")'
      );
      source = replace(
        source,
        'if err := validateEngineGraph(context.Background(), "test", valid); err != nil {',
        'err := validateEngineGraph(context.Background(), "test", valid)\n\tobserveSourcePreflightBound("nil forest owner", err)\n\tif err != nil {'
      );
      const test = 'func TestEnginePreflightBoundsCapacityDepthCyclesAndNilRecords(t *testing.T) {';
      const [prefix, bounds] = source.split(test);
      assert(bounds, test);
      const validate = 'err := validateEngineGraph(context.Background(), "test", g)';
      assert.equal(bounds.split(validate).length, 11);
      return (
        prefix +
        test +
        bounds.replaceAll(validate, validate + '\n\t\tobserveSourcePreflightBound(t.Name(), err)')
      );
    },
  },
});
const native = [
  'source_preflight_counts_hidden_nodes_and_accepts_the_nil_forest_owner',
  'source_preflight_bounds_runtime_capacity_and_ownership',
].flatMap((test) =>
  execFileSync(resolve(nativeTests), [test, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 1_000_000,
  }).split('\n')
);

function observations(lines, source) {
  const prefix = 'TALA_SOURCE_PREFLIGHT_BOUND ';
  const result = new Map();
  for (const line of lines) {
    const start = line.indexOf(prefix);
    if (start < 0) continue;
    const [name, raw] = JSON.parse(line.slice(start + prefix.length));
    const key = name.split('/').at(-1).replaceAll('_', ' ');
    const match = source ? reason(raw) : raw;
    assert(!result.has(key), key);
    result.set(key, match);
  }
  return result;
}

function reason(message) {
  if (message === '<nil>') return 'accepted';
  for (const text of [
    'unique node count',
    'topology references',
    'route point count',
    'nil container child',
    'tree child cycle',
  ]) {
    if (message.includes(text)) return text;
  }
  const match = /^TALA engine (.+ (?:cycle|depth)) (?:detected|exceeds)/.exec(message);
  assert(match, message);
  return match[1];
}

const expected = observations(go, true);
assert.equal(expected.size, 14);
assert.equal(expected.get('nil structural child'), 'nil container child');
expected.delete('nil structural child');
assert.deepEqual(observations(native, false), expected);
console.log(
  'Matched both hidden-node/forest checks and 11 capacity/depth/cycle subcases against pinned Go. The upstream ledger separately proves the Rust container slice rejects a missing child at compile time.'
);
