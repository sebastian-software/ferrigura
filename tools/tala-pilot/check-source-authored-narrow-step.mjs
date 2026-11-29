import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const test = 'TestNarrowStepWithInteriorIconRenders';

async function renderWitness(nativeShapes) {
  return observeSourceTest(d2, {
    observer: 'trace-source-authored-tree-captions-test.go.txt',
    testPattern: `^${test}$`,
    sourceHooks: {
      'large_routing_test.go': (source) => {
        const statement =
          'return d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}})';
        assert.equal(source.split(statement).length, 2);
        return source.replace(
          statement,
          `input := authoredDecorationInput(g)
          if err := d2talalayout.Layout(ctx, g, &d2talalayout.Options{Seeds: []int64{seed}}); err != nil {
            return err
          }
          emitAuthoredHierarchyLayout(t, g, seed, input)
          return nil`
        );
      },
      'step_grouping_test.go': (source) => {
        const from = source.indexOf(`func ${test}(`);
        const to = source.indexOf('\nfunc ', from + 1);
        assert(from >= 0 && to > from);
        let testSource = source.slice(from, to);
        const render = '\tsvg, err := d2svg.Render(d, &d2svg.RenderOpts{})';
        assert.equal(testSource.split(render).length, 2);
        if (nativeShapes) {
          for (const row of nativeShapes) {
            assert.match(row.id, /^[A-Z]$/);
            for (const value of [...row.box, row.iconPosition ?? 0])
              assert(Number.isSafeInteger(value));
          }
          const exportNative = nativeShapes
            .map(({ id, box, iconPosition }) => {
              const [x, y, width, height] = box;
              const anchor =
                iconPosition === null ? '""' : `label.Position(${iconPosition}).String()`;
              return `case "${id}":
                shape.Pos.X, shape.Pos.Y, shape.Width, shape.Height = ${x}, ${y}, ${width}, ${height}
                shape.IconPosition = ${anchor}`;
            })
            .join('\n');
          testSource = testSource.replace(
            render,
            `for slot := range d.Shapes {
            shape := &d.Shapes[slot]
            switch shape.ID {
              ${exportNative}
              default: t.Fatalf("unexpected shape %q", shape.ID)
            }
          }
          d.Connections = d.Connections[:0]
          ${render}`
          );
        }
        const condition = '\tif len(d.Shapes) != 2 || len(d.Connections) != 0';
        assert.equal(testSource.split(condition).length, 2);
        testSource = testSource.replace(
          condition,
          `emitOrdinaryRouteMetric(t, treeCaptionPacket{
          "shapes": d.Shapes, "svg": string(svg),
        })
        ${condition}`
        );
        let traced = source.slice(0, from) + testSource + source.slice(to);
        if (nativeShapes) {
          traced = traced.replace('import (', 'import (\n\t"github.com/d2lang/d2/lib/label"');
        }
        return traced;
      },
    },
  });
}

function one(lines, prefix) {
  const rows = lines.filter((line) => line.startsWith(prefix));
  assert.equal(rows.length, 1, prefix);
  return JSON.parse(rows[0].slice(prefix.length));
}

const output = await renderWitness(null);
const row = one(output, 'TALA_AUTHORED_HIERARCHY ');
const stock = one(output, 'TALA_AUTHORED_ORDINARY_METRIC ').metric;
const renderedImages = [...stock.svg.matchAll(/<image\b[^>]*>/g)].map(([tag]) => tag);
assert.equal(renderedImages.length, 1);
assert.match(renderedImages[0], /href="status\.svg"/);
const imageBox = ['x', 'y', 'width', 'height'].map((attr) => {
  const value = new RegExp(`\\b${attr}="([^"]+)"`).exec(renderedImages[0])?.[1];
  assert(value, attr);
  const number = Number(value);
  assert(Number.isFinite(number), attr);
  return number;
});
assert(imageBox[2] >= 0 && imageBox[3] >= 0);
const ids = row.scenario.input.graph.nodes.map(({ id }) => id);
assert.equal(row.scenario.input.graph.direction, '');
delete row.scenario.input.graph.direction;
assert.equal(row.name, test);
assert.deepEqual(ids, ['A', 'B']);
assert.equal(row.routes.length, 0);
assert.equal(row.edgeLabels.length, 0);
const receipt = { ...row, imageBox };
if (capture) {
  await writeFile(resolve(capture), JSON.stringify(receipt) + '\n');
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/narrow-step-export.json',
    import.meta.url
  );
  assert.deepEqual(receipt, JSON.parse(await readFile(fixture, 'utf8')));
}
const [actual] = JSON.parse(
  execFileSync(resolve(native), ['--source-authored-layout'], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify([row.scenario]),
  })
);
assert.equal(actual.edgeOrder, null);
assert.deepEqual(actual.preservedObjects, [true, true]);
assert.deepEqual(actual.preservedEdges, [false]);
assert.deepEqual(
  actual.objects.map(({ topLeft, size }) => [...topLeft, ...size]),
  row.boxes
);
assert.deepEqual(
  actual.objects.map(({ labelPosition, iconPosition, labelSize }) => ({
    labelPosition,
    iconPosition,
    labelSize,
  })),
  row.nodeLabels
);
const nativeShapes = actual.objects.map(({ topLeft, size, iconPosition }, slot) => ({
  id: ids[slot],
  box: [...topLeft, ...size].map(Math.trunc),
  iconPosition,
}));
const rerender = await renderWitness(nativeShapes);
const rendered = one(rerender, 'TALA_AUTHORED_ORDINARY_METRIC ').metric;
assert.deepEqual(rendered, stock);
console.log(
  `Narrow native Step layout supplies the original D2 SVG byte-for-byte (icon ${imageBox.join(', ')}).`
);
