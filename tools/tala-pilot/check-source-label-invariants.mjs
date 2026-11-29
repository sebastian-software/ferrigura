import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, nativeTests, capture] = process.argv.slice(2);
assert(d2 && nativeTests, 'Pass the pinned D2 checkout and native test executable.');
const prefix = 'TALA_SOURCE_LABEL_INVARIANT ';
const arrowheads = 'layout_graph::source_views::label_placement::invariants::';
const targets = new Map([
  [
    'TestPositionArrowheadLabelOwnsRenderedRecord',
    `${arrowheads}source_arrowhead_captions_own_their_edge_end_text_and_area`,
  ],
  [
    'TestReversedArrowheadLabelMatchesAuthoredRoute',
    `${arrowheads}source_reversed_arrowhead_captions_match_short_authored_routes`,
  ],
  [
    'TestLabelPlacementRunsFullTopologyPreflightBeforeScratchAllocation',
    `${arrowheads}source_label_placement_rejects_hidden_capacity_before_allocating_scratch`,
  ],
]);
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-label-invariants-test.go.txt',
  packageName: 'labeling',
  testPattern: `^(${[...targets.keys()].join('|')})$`,
  sourceHooks: {
    'arrowhead_test.go': (source) => {
      assert.equal(source.split('PositionArrowheadLabel(').length - 1, 4);
      return source.replaceAll('PositionArrowheadLabel(', 'tracePositionArrowheadLabel(t, ');
    },
    'atomicity_test.go': (source) => {
      const name = 'func TestLabelPlacementRunsFullTopologyPreflightBeforeScratchAllocation';
      const following = 'func TestLabelPlacementRejectsNilContext';
      assert.equal(source.split(name).length, 2);
      assert.equal(source.split(following).length, 2);
      const start = source.indexOf(name);
      const end = source.indexOf(following);
      const fn = source.slice(start, end);
      const statement = 'err := test.run(g)';
      assert.equal(fn.split(statement).length, 2);
      return (
        source.slice(0, start) +
        fn.replace(statement, `${statement}\n            traceLabelTopologyCheck(t, g, err)`) +
        source.slice(end)
      );
    },
  },
});
const cases = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 10);
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + cases.map((entry) => JSON.stringify(entry)).join(',\n') + '\n]\n'
  );
} else {
  const pinned = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/label_placement/invariants.json',
    import.meta.url
  );
  assert.deepEqual(cases, JSON.parse(await readFile(pinned, 'utf8')));
}
for (const test of targets.values()) {
  const result = execFileSync(resolve(nativeTests), ['--exact', test, '--quiet'], {
    encoding: 'utf8',
    timeout: 30_000,
  });
  assert.match(result, /1 passed; 0 failed/, test);
}
console.log(
  `${cases.length} source label ownership, authored reversal and topology checks match the native tests.`
);
