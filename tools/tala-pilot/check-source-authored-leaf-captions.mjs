import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const counts = new Map([
  ['TestTreeNonadjacentLeafAnnotations', 8],
  ['TestHorizontalPinnedTreeKeepsTerminalCaptionClearance', 1],
]);
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${[...counts.keys()].join('|')})$`,
  sourceHooks: {
    'leaf_caption_rank_test.go': (source) => {
      const overlap = 'if a.Overlaps(*b) {';
      const connections = 'for _, edge := range diagram.Connections {';
      const captions = 'for _, other := range captions {';
      for (const statement of [overlap, connections, captions])
        assert.equal(source.split(statement).length, 2);
      return source
        .replace(
          overlap,
          `emitAuthoredLeafCaption(t, 0, 1, *a)
        emitAuthoredLeafCaption(t, 2, 0, *b)
        ${overlap}`
        )
        .replace(connections, 'for edgeSlot, edge := range diagram.Connections {')
        .replace(
          captions,
          `emitAuthoredLeafCaption(t, edgeSlot, 0, *b)
          ${captions}`
        );
    },
    'large_routing_test.go': (source) => {
      const statement =
        'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
      assert.equal(source.split(statement).length, 2);
      return source.replace(
        statement,
        `input := authoredHierarchyInput(g)
        if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil {
          return err
        }
        emitAuthoredHierarchyLayout(t, g, seed, input)
        return nil`
      );
    },
  },
});
function packets(prefix) {
  return output
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
}
const rows = packets('TALA_AUTHORED_HIERARCHY ');
const labels = packets('TALA_AUTHORED_LEAF_CAPTION ');
assert.equal(labels.length, 20);
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const row of rows) {
  const { graph } = row.scenario.input;
  for (const scope of [graph, ...graph.nodes]) {
    const direction = directions[scope.direction];
    if (direction) scope.direction = direction;
    else delete scope.direction;
  }
  row.captions = labels
    .filter(({ name }) => name === row.name)
    .map(({ name, ...caption }) => caption);
}
for (const [name, count] of counts) {
  assert.equal(rows.filter((row) => row.name.split('/')[0] === name).length, count, name);
}
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/leaf-captions.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
}
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ scenario }) => scenario)),
  })
);
assert.equal(actual.length, rows.length);
for (const [index, { name, boxes, routes, nodeLabels, edgeLabels }] of rows.entries()) {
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
console.log(`${rows.length} authored tree leaf caption layouts match Go.`);
