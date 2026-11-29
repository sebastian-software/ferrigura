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
  observer: 'trace-source-graph-hints-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^Test(SnapshotSlotsLookupIgnoresStaleHints|ValidateEngineGraphHintsMatchMaps)$',
  sourceHooks: {
    'preflight_hints_test.go'(source) {
      source = replace(
        source,
        'switch r.Intn(8) {',
        'mutation := r.Intn(8)\n\t\tswitch mutation {'
      );
      source = replace(
        source,
        'for _, graph := range order {',
        'observed := make([]string, 0, len(order))\n\t\tfor _, graph := range order {'
      );
      source = replace(
        source,
        'if hinted != "<nil>" {',
        'observed = append(observed, sourcePreflightStatus(hinted))\n\t\t\tif hinted != "<nil>" {'
      );
      return replace(
        source,
        '\n\t}\n\tif failures == 0 {',
        '\n\t\tobserveSourceGraphHints("preflight hints", seed, mutation, order[0] == sub, observed)\n\t}\n\tif failures == 0 {'
      );
    },
    'snapshot_slots_test.go'(source) {
      source = replace(
        source,
        'for i, slots := range sets {',
        'for i, slots := range sets {\n\t\t\tobserved := make([]int, 0, len(nodes))'
      );
      source = replace(
        source,
        'if got := slots.slotOf(node); got != slot {',
        'got := slots.slotOf(node)\n\t\t\t\tobserved = append(observed, got)\n\t\t\t\tif got != slot {'
      );
      return replace(
        source,
        'if got := slots.slotOf(&copied); got != -1 {',
        'observeSourceSnapshotSlotTrial(trial, i, &copied, observed)\n\t\t\tif got := slots.slotOf(&copied); got != -1 {'
      );
    },
  },
});
const rust = [
  'source_engine_preflight_hints_match_shared_map_validation',
  'source_snapshot_slots_ignore_stale_hints_and_value_copies',
].flatMap((test) =>
  execFileSync(resolve(nativeTests), [test, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 2_000_000,
  }).split('\n')
);

function observations(lines) {
  const prefix = 'TALA_SOURCE_GRAPH_HINTS ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = observations(go);
const actual = observations(rust);
for (const [kind, count] of [
  ['preflight hints', 3000],
  ['snapshot slots', 600],
]) {
  const cases = expected.filter((row) => row[0] === kind);
  const outcomes = actual.filter((row) => row[0] === kind);
  assert.equal(cases.length, count, kind);
  assert.equal(outcomes.length, count, kind);
  for (let index = 0; index < count; index++) {
    assert.deepEqual(outcomes[index], cases[index], `${kind} row ${index}`);
  }
}
console.log(
  'Matched 12,000 alternating hinted/shared preflights and all 38,400 ordered snapshot lookups against pinned Go.'
);
