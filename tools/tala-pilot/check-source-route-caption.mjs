import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native, capture] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const prefix = 'FERRIGURA_ROUTE_CAPTION ';
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-route-caption-test.go.txt',
  packageName: 'routing',
  testPattern:
    '^Test(FerriguraSourceRouteCaption|FilterEdgeAncestorsOwnsRoutingObstaclePolicy|RouteLabelBoxesHitsMatchScan)$',
  sourceHooks: {
    'ovg_crossing_index_shared_test.go': (source) => {
      const links = 'for _, edge := range append(append([]*OVGEdge{}, ovg.Edges...), extra)';
      const hit = 'got := boxes.hitsFor(edge)';
      assert.equal(source.split(links).length, 2);
      assert.equal(source.split(hit).length, 2);
      return source
        .replace(links, links.replace('_,', 'slot,'))
        .replace(hit, hit + '\n\t\t\tobserveSourceLabelBoxHit(t, round, slot, got)');
    },
    'filter_test.go': (source) => {
      const next = '\n}\n\n// filterEdgeAncestors is the unguarded reference';
      assert.equal(source.split(next).length, 2);
      return source.replace(
        next,
        '\n\tobserveSourceCaptionAncestorFilter(got, guard, limited)' + next
      );
    },
  },
});
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 61);
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-route-caption'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(cases.map(({ input }) => input)),
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
console.log(
  `Matched ${cases.length} pinned route caption boxes, cost bits, work and cancellation outcomes.`
);

assert.deepEqual(
  observed.filter((line) => line.startsWith('TALA_SOURCE_CAPTION_ANCESTORS ')),
  ['TALA_SOURCE_CAPTION_ANCESTORS nodes=[2 3 4] full=4 limited=3']
);

const hitPrefix = 'TALA_SOURCE_LABEL_BOX_HITS ';
const hits = observed
  .filter((line) => line.startsWith(hitPrefix))
  .map((line) => JSON.parse(line.slice(hitPrefix.length)));
assert.equal(hits.length, 42);
assert.deepEqual(
  hits.slice(0, 21).map(({ hits }) => hits),
  hits.slice(21).map(({ hits }) => hits)
);
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + hits.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/weighted/label-box-hits.json',
    import.meta.url
  );
  assert.deepEqual(hits, JSON.parse(await readFile(fixture, 'utf8')));
}
console.log('Matched 42 pinned indexed and detached route label-box queries.');
