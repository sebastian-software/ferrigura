// Replay the pinned D2 layout callbacks for decorated diagrams and centered branches.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const fixture = new URL(
  '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/decoration-geometry.json',
  import.meta.url
);
const expected = JSON.parse(await readFile(fixture, 'utf8'));
const tests = [...new Set(expected.map(({ name }) => name.split('/')[0]))];
assert.equal(tests.length, 10);
const prefix = 'TALA_AUTHORED_DECORATION ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${tests.join('|')})$`,
  sourceHooks: {
    'large_routing_test.go': (source) => {
      const layout =
        'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
      const router = 'return d2talalayout.RouteEdges, nil';
      assert.equal(source.split(layout).length, 2);
      assert.equal(source.split(router).length, 2);
      return source
        .replace(
          layout,
          `input := authoredDecorationInput(g)
        if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil { return err }
        recordAuthoredDecoration(t, g, seed, input)
        return nil`
        )
        .replace(
          router,
          `return func(ctx context.Context, g *d2graph.Graph, selected []*d2graph.Edge) error {
        fmt.Println("TALA_AUTHORED_DECORATION_ROUTE")
        return d2talalayout.RouteEdges(ctx, g, selected)
      }, nil`
        );
    },
  },
});
assert(
  !output.includes('TALA_AUTHORED_DECORATION_ROUTE'),
  'A standalone routing callback needs its own replay.'
);
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const { scenario } of rows) {
  const { graph } = scenario.input;
  for (const object of [graph, ...graph.nodes]) {
    const direction = directions[object.direction];
    if (direction) object.direction = direction;
    else delete object.direction;
  }
}
const byName = (left, right) => left.name.localeCompare(right.name);
assert.deepEqual(rows.toSorted(byName), expected.toSorted(byName));
const large = rows.filter(({ name }) => name.startsWith('TestLargeContainerRouting/'));
compareLayouts(
  rows.filter((row) => !large.includes(row)),
  60_000
);
for (const row of large) compareLayouts([row], 90_000);

function compareLayouts(cases, timeout) {
  const actual = JSON.parse(
    execFileSync(resolve(native), ['--source-authored-layout'], {
      encoding: 'utf8',
      timeout,
      maxBuffer: 16_000_000,
      input: JSON.stringify(cases.map(({ scenario }) => scenario)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, boxes, routes, nodeLabels, edgeLabels }] of cases.entries()) {
    const { objects, edges, edgeLabelSizes } = actual[index];
    assert.deepEqual(
      objects.map(({ topLeft, size }) => [...topLeft, ...size]),
      boxes,
      name
    );
    assert.deepEqual(
      edges.map(({ points }) => points.map(({ x, y }) => [x, y])),
      routes,
      name
    );
    assert.deepEqual(
      objects.map(({ labelPosition, iconPosition, labelSize }) => ({
        labelPosition,
        iconPosition,
        labelSize,
      })),
      nodeLabels,
      name
    );
    assert.deepEqual(
      edges.map(({ isCurve, labelPosition, labelPercentage }, edge) => ({
        isCurve,
        labelPosition,
        labelPercentage,
        labelSize: edgeLabelSizes[edge],
      })),
      edgeLabels,
      name
    );
  }
}
const samples = output.flatMap((line) => {
  const peak = /peak route-search work: (\d+) of (\d+) units/.exec(line);
  return peak ? [[Number(peak[1]), Number(peak[2])]] : [];
});
assert.equal(samples.length, 3);
assert(samples.every(([used, limit]) => used > 0 && used < limit));
console.log(
  `${rows.length} authored layouts match Go boxes, routes and labels, including the three large-container seeds.`
);
