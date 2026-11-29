// Observe translation and layout in the original D2 edge-label tests.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native proof executable.');
const tests = [
  'TestTranslateGraphPreservesExistingEdgeLabelGeometry',
  'TestTranslateGraphKeepsFreshEdgeLabelPlacementUnset',
  'TestLayoutIgnoresValidExistingEdgeLabelGeometry',
  'TestInvalidEdgeLabelPercentageIsRejectedAtomically',
];
const output = await observeSourceTest(d2, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  observerPackage: 'd2talalayout',
  testPattern: `^(${tests.join('|')})$`,
  sourceHooks: {
    'reroute_label_geometry_test.go'(source) {
      const insert = (statement, replacement) => {
        assert.equal(source.split(statement).length, 2, statement);
        source = source.replace(statement, replacement);
      };
      insert('"context"', '"context"\n "encoding/json"');
      const existing =
        'got := actual.LabelTopLeft(actual.Label.Position, actual.Label.Width, actual.Label.Height)';
      insert(existing, `${existing}\n emitRerouteTranslation(t, graph, actual, got)`);
      const fresh = 'if actual.Label.Position != label.Unset || actual.LabelPercentage != 0 {';
      insert(fresh, `emitRerouteTranslation(t, graph, actual, nil)\n ${fresh}`);
      const layout =
        'if err := Layout(t.Context(), graph, &Options{Seeds: []int64{1}, MaxConcurrency: 1}); err != nil {';
      insert(layout, `captured, _ := captureCompoundDecorationRouteInput(graph, nil)\n ${layout}`);
      const encoded = 'serialized, err := d2graph.SerializeGraph(graph)';
      insert(
        encoded,
        `emitRerouteObservation(t, "layout", treeCaptionPacket{"scenario":treeCaptionPacket{"input":captured["input"], "seeds":[]int64{1}}, "expected":authoredLayoutGeometry(graph)})\n ${encoded}`
      );
      const invalid =
        'if existing.LabelPercentage != percentage || math.Float64bits(*percentage) != math.Float64bits(invalid) {';
      insert(
        invalid,
        `emitRerouteInvalid(t, graph, selected, operation.name, invalid)\n ${invalid}`
      );
      return source + buildHelpers();
    },
  },
});

const prefix = 'TALA_AUTHORED_REROUTE_LABEL ';
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
const directions = { right: 'LR', left: 'RL', up: 'BT', down: 'TB' };
for (const row of rows) {
  const { graph } = row.input ?? row.scenario.input;
  for (const object of [graph, ...graph.nodes]) {
    const direction = directions[object.direction];
    if (direction) object.direction = direction;
    else delete object.direction;
  }
}
const fixture = new URL(
  '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/reroute-label-geometry.json',
  import.meta.url
);
assert.deepEqual(rows, JSON.parse(await readFile(fixture, 'utf8')));
const program = resolve(native);
function replay(mode, input) {
  return JSON.parse(
    execFileSync(program, [`--source-authored-${mode}`], {
      encoding: 'utf8',
      timeout: 60_000,
      maxBuffer: 16_000_000,
      input: JSON.stringify(input),
    })
  );
}
const translation = rows.filter(({ family }) => family === 'translation');
const translated = replay(
  'edges',
  translation.map(({ input }) => input)
);
for (const [index, { expected, name }] of translation.entries()) {
  assert.equal(translated[index].error, null, name);
  assert.deepEqual(translated[index].edges[0].labelGeometry, expected, name);
}
const layouts = rows.filter(({ family }) => family === 'layout');
const rendered = replay(
  'layout',
  layouts.map(({ scenario }) => scenario)
);
for (const [index, { expected, name }] of layouts.entries()) {
  const { objects, edges, edgeLabelSizes } = rendered[index];
  assert.deepEqual(
    objects.map(({ topLeft, size }) => [...topLeft, ...size]),
    expected.boxes,
    name
  );
  assert.deepEqual(
    edges.map(({ points }) => points.map(({ x, y }) => [x, y])),
    expected.routes,
    name
  );
  assert.deepEqual(
    objects.map(({ labelPosition, iconPosition, labelSize }) => ({
      labelPosition,
      iconPosition,
      labelSize,
    })),
    expected.nodeLabels,
    name
  );
  assert.deepEqual(
    edges.map(({ isCurve, labelPosition, labelPercentage }, edge) => ({
      isCurve,
      labelPosition,
      labelPercentage,
      labelSize: edgeLabelSizes[edge],
    })),
    expected.edgeLabels,
    name
  );
}
const invalid = rows.filter(({ family }) => family === 'invalid');
const rejects = replay(
  'edges',
  invalid.map(({ input }) => input)
);
for (const [index, { input, operation, name }] of invalid.entries()) {
  assert.equal(rejects[index].error, 'invalidLabelPercentage', name);
  const [mode, options] =
    operation === 'Layout' ? ['layout', { seeds: [1] }] : ['positioned', { requested: [1] }];
  const result = spawnSync(program, [`--source-authored-${mode}`], {
    encoding: 'utf8',
    timeout: 60_000,
    input: JSON.stringify([{ input, ...options }]),
  });
  assert.ifError(result.error);
  assert.equal(result.status, 1, name);
  assert.equal(result.stderr.trim(), 'Error: InvalidGraph', name);
}
console.log(
  `${rows.length} original Go edge-label translations, layouts and rejections match Rust.`
);

function buildHelpers() {
  return String.raw`
func emitRerouteObservation(t *testing.T, family string, row treeCaptionPacket) {
  t.Helper()
  row["name"], row["family"] = t.Name(), family
  encoded, err := json.Marshal(row)
  if err != nil { t.Fatal(err) }
  fmt.Printf("TALA_AUTHORED_REROUTE_LABEL %s\n", encoded)
}

func emitRerouteTranslation(t *testing.T, graph *d2graph.Graph, actual *layoutgraph.Edge, origin *geo.Point) {
  capture, _ := captureCompoundDecorationRouteInput(graph, nil)
  input := capture["input"].(treeCaptionPacket)
  input["positioned"], input["observeLabelGeometry"] = true, true
  result := treeCaptionPacket{"placed":actual.Label.Position != label.Unset, "percentage":actual.LabelPercentage, "origin":origin}
  emitRerouteObservation(t, "translation", treeCaptionPacket{"input":input, "expected":result})
}

func emitRerouteInvalid(t *testing.T, graph *d2graph.Graph, selected *d2graph.Edge, operation string, invalid float64) {
  capture, _ := captureCompoundDecorationRouteInput(graph, []*d2graph.Edge{selected})
  input := capture["input"].(treeCaptionPacket)
  input["edges"].([]treeCaptionPacket)[0]["labelPercentage"] = fmt.Sprintf("%016x", math.Float64bits(invalid))
  emitRerouteObservation(t, "invalid", treeCaptionPacket{"input":input, "operation":operation})
}
`;
}
