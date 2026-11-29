import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and the native proof executable.');
const test = 'TestLargeNestedSketchRouting';
const prefix = 'TALA_AUTHORED_DECORATION ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^${test}$`,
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
        fmt.Println("TALA_NESTED_SKETCH_ROUTE_ONLY")
        return d2talalayout.RouteEdges(ctx, g, selected)
      }, nil`
        );
    },
  },
});
assert(
  !output.includes('TALA_NESTED_SKETCH_ROUTE_ONLY'),
  'Replay standalone callbacks separately if present.'
);
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 1);
const [row] = rows;
assert.equal(row.name, test);
assert.deepEqual(row.scenario.seeds, [1]);
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
const { graph } = row.scenario.input;
for (const scope of [graph, ...graph.nodes]) {
  const direction = directions[scope.direction];
  if (direction) scope.direction = direction;
  else delete scope.direction;
}
const samples = output.flatMap((line) => {
  const peak = /peak route-search work: (\d+) of (\d+) units/.exec(line);
  return peak ? [[Number(peak[1]), Number(peak[2])]] : [];
});
assert.equal(samples.length, 1);
[[row.goPeak, row.searchLimit]] = samples;
assert(row.goPeak > 0 && row.goPeak < row.searchLimit);
assert.equal(row.boxes.length, 168);
assert.equal(row.routes.length, 230);
assert(row.routes.every((route) => route.length >= 2));
if (capture) {
  await writeFile(resolve(capture), JSON.stringify(row) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/nested-sketch.json',
    import.meta.url
  );
  assert.deepEqual(row, JSON.parse(await readFile(fixture, 'utf8')));
}
const [actual] = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 300_000,
    maxBuffer: 16_000_000,
    input: JSON.stringify([row.scenario]),
  })
);
const { objects, edges, edgeLabelSizes } = actual;
assert.deepEqual(
  objects.map(({ topLeft, size }) => [...topLeft, ...size]),
  row.boxes
);
assert.deepEqual(
  edges.map(({ points }) => points.map(({ x, y }) => [x, y])),
  row.routes
);
assert.deepEqual(
  objects.map(({ labelPosition, iconPosition, labelSize }) => ({
    labelPosition,
    iconPosition,
    labelSize,
  })),
  row.nodeLabels
);
assert.deepEqual(
  edges.map(({ isCurve, labelPosition, labelPercentage }, slot) => ({
    isCurve,
    labelPosition,
    labelPercentage,
    labelSize: edgeLabelSizes[slot],
  })),
  row.edgeLabels
);
console.log(
  `The nested Sketch layout matches all 168 boxes and 230 routes. Go peak route-search work ${row.goPeak}/${row.searchLimit}.`
);
