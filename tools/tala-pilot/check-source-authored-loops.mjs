import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const tests = new Map([
  ['TestHierarchyLoopsClearNeighboringRanks', 4],
  ['TestSelfLoopArrowheadLabelsUseSeparatePorts', 1],
]);
const prefix = 'TALA_AUTHORED_HIERARCHY ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  testPattern: `^(${[...tests.keys()].join('|')})$`,
  sourceHooks: {
    'loop_clearance_test.go': (source) => {
      const statement = 'if labels[0].Overlaps(labels[1]) || targets[0] == targets[1] {';
      assert.equal(source.split(statement).length, 2);
      return source.replace(
        statement,
        `emitLoopRenderLabels(t, labels, targets)
        ${statement}`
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
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const terminalsPrefix = 'TALA_AUTHORED_LOOP_TERMINALS ';
const rendered = output
  .filter((line) => line.startsWith(terminalsPrefix))
  .map((line) => JSON.parse(line.slice(terminalsPrefix.length)));
assert.equal(rendered.length, 1);
const [{ name: terminalName, ...terminalLabels }] = rendered;
const terminals = rows.find(({ name }) => name === terminalName);
assert(terminals);
terminals.terminalLabels = terminalLabels;
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const row of rows) {
  const { graph } = row.scenario.input;
  for (const object of [graph, ...graph.nodes]) {
    const direction = directions[object.direction];
    if (direction) object.direction = direction;
    else delete object.direction;
  }
}
for (const [name, count] of tests) {
  assert.equal(rows.filter((row) => row.name.split('/')[0] === name).length, count, name);
}
if (capture) {
  await writeFile(
    resolve(capture),
    '[\n' + rows.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/loop-clearance.json',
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
console.log(`${rows.length} authored loop clearance layouts match Go.`);
