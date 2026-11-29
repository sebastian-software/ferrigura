// Compare the pinned authored tree joins with the native layout transaction.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and the Rust pilot executable.');
const test = 'TestPinnedTreeJoinPlacesSourcesUpstream';
const prefix = 'TALA_FIXED_TREE ';
const output = await observeSourceTest(d2, {
  observer: 'trace-source-fixed-tree-join-test.go.txt',
  testPattern: `^${test}$`,
  sourceHooks: {
    'large_routing_test.go': (source) => {
      const statement =
        'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
      assert.equal(source.split(statement).length, 2);
      return source.replace(
        statement,
        `input := fixedTreeInput(g)
        if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil {
          return err
        }
        emitFixedTreeLayout(t, g, seed, input)
        return nil`
      );
    },
  },
});
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.deepEqual(
  rows.map(({ name }) => name),
  ['right', 'left', 'up', 'down'].map((direction) => `${test}/${direction}`)
);
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const { scenario } of rows) {
  const graph = scenario.input.graph;
  graph.direction = directions[graph.direction];
}
const fixture = new URL(
  '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/fixed-tree-joins.json',
  import.meta.url
);
assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify(rows.map(({ scenario }) => scenario)),
  })
);
assert.equal(actual.length, rows.length);
for (const [index, { name, boxes, routes }] of rows.entries()) {
  const { objects, edges } = actual[index];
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
}
console.log('Four fixed authored tree joins match Go boxes and routes.');
