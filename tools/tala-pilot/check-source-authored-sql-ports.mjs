// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native, receipt] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and native probe.');
const prefix = 'TALA_AUTHORED_SQL_PORTS ';

function insert(source, anchor, added, before = false) {
  assert.equal(source.split(anchor).length, 2, anchor);
  return source.replace(anchor, before ? added + anchor : anchor + added);
}

const tests = [
  'TestSQLTableRowPortsWithPlainEndpoint',
  'TestSQLRowBindingsSurviveRouting',
  'TestPartialSQLLoopReroutingRespectsFrozenLanes',
];
const go = await observeSourceTest(checkout, {
  observer: 'trace-source-authored-tree-captions-test.go.txt',
  observerPackage: 'd2talalayout',
  testPattern: `^(${tests.join('|')})$`,
  sourceHooks: {
    'sql_table_ports_test.go'(source) {
      source = insert(source, '"context"', '\n\t"encoding/json"\n\t"fmt"');
      source = insert(
        source,
        '\t\t\t\t\tif err := operation.run(t.Context(), graph, edge);',
        `\t\t\t\t\tvar start sqlSourceObservation
\t\t\t\t\tif operation.name == "Layout" {
\t\t\t\t\t\tstart = startSQLObservation(graph, nil, []int64{1})
\t\t\t\t\t} else {
\t\t\t\t\t\tstart = startSQLObservation(graph, []*d2graph.Edge{edge}, nil)
\t\t\t\t\t}
`,
        true
      );
      const plainRun =
        '\t\t\t\t\tif err := operation.run(t.Context(), graph, edge); err != nil {\n\t\t\t\t\t\tt.Fatal(err)\n\t\t\t\t\t}';
      source = insert(source, plainRun, '\n\t\t\t\t\temitSQLObservation(t, graph, "plain", start)');
      const rowRun = '\t\t\tif err := DefaultLayout(t.Context(), g);';
      source = insert(
        source,
        rowRun,
        '\t\t\tlayoutStart := startSQLObservation(g, nil, []int64{1, 2, 3})\n',
        true
      );
      source = insert(
        source,
        '\t\t\tfor _, operation := range []string{"layout", "reroute"} {',
        '\t\t\temitSQLObservation(t, g, "layout", layoutStart)\n',
        true
      );
      const rowRoute =
        '\t\t\t\t\tif err := RouteEdges(t.Context(), g, g.Edges); err != nil {\n\t\t\t\t\t\tt.Fatal(err)\n\t\t\t\t\t}';
      source = insert(
        source,
        rowRoute,
        '\t\t\t\t\trouteStart := startSQLObservation(g, g.Edges, nil)\n',
        true
      );
      source = insert(
        source,
        rowRoute,
        '\n\t\t\t\t\temitSQLObservation(t, g, "reroute", routeStart)'
      );
      source = insert(
        source,
        '\tif err := DefaultLayout(t.Context(), g); err != nil {\n\t\tt.Fatal(err)\n\t}',
        '\tpartialLayoutStart := startSQLObservation(g, nil, []int64{1, 2, 3})\n',
        true
      );
      source = insert(
        source,
        '\tselected, frozen := g.Edges[0], g.Edges[1]',
        '\temitSQLObservation(t, g, "layout", partialLayoutStart)\n\tpartialPass := 0\n',
        true
      );
      const partial =
        '\t\tif err := RouteEdges(t.Context(), g, []*d2graph.Edge{selected}); err != nil {\n\t\t\tt.Fatal(err)\n\t\t}';
      source = insert(
        source,
        partial,
        '\t\tpartialStart := startSQLObservation(g, []*d2graph.Edge{selected}, nil)\n',
        true
      );
      source = insert(
        source,
        partial,
        '\n\t\temitSQLObservation(t, g, fmt.Sprintf("partial-%d", partialPass), partialStart)\n\t\tpartialPass++'
      );
      return source + sqlHelpers();
    },
  },
});

const rows = go
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 25);
const captures = [];
for (const row of rows) {
  let actual;
  try {
    [actual] = JSON.parse(
      execFileSync(resolve(native), [`--source-authored-${row.mode}`], {
        encoding: 'utf8',
        timeout: 60_000,
        input: JSON.stringify([row.scenario]),
        stdio: ['pipe', 'pipe', 'pipe'],
      })
    );
    if (row.mode === 'layout') actual = { objects: actual.objects, edges: actual.edges };
  } catch (error) {
    actual = { error: String(error.stderr || error.message).trim() };
  }
  captures.push({ ...row, actual });
}
if (receipt) {
  await writeFile(
    resolve(receipt),
    '[\n' + captures.map((row) => JSON.stringify(row)).join(',\n') + '\n]\n'
  );
}
for (const { name, expected, actual } of captures) assert.deepEqual(actual, expected, name);
console.log(
  `Matched ${captures.length} original authored SQL layout and selected rerouting results.`
);

function sqlHelpers() {
  return `
type sqlSourceObservation struct {
    mode string
    scenario treeCaptionPacket
    before []compoundRouteBefore
}

func startSQLObservation(g *d2graph.Graph, selected []*d2graph.Edge, seeds []int64) sqlSourceObservation {
    scenario, before := captureCompoundDecorationRouteInput(g, selected)
    input := scenario["input"].(treeCaptionPacket)
    for slot, object := range g.Objects {
        if object.Shape.Value == d2target.ShapeSQLTable {
            geometry := input["objects"].([]treeCaptionPacket)[slot]["geometry"].(treeCaptionPacket)
            geometry["sqlShape"], geometry["sqlColumns"] = true, len(object.SQLTable.Columns)
        }
    }
    if seeds != nil {
        return sqlSourceObservation{"layout", treeCaptionPacket{"input": input, "seeds": seeds}, before}
    }
    return sqlSourceObservation{"positioned", scenario, before}
}

func emitSQLObservation(t *testing.T, g *d2graph.Graph, step string, start sqlSourceObservation) {
    t.Helper()
    slots := make(map[*d2graph.Object]int, len(g.Objects))
    objects := make([]treeCaptionPacket, 0, len(g.Objects))
    for slot, object := range g.Objects {
        slots[object] = slot
        var font any
        if object.Style.FontSize != nil { font = object.Style.FontSize.Value }
        objects = append(objects, treeCaptionPacket{
            "topLeft": [2]float64{object.TopLeft.X, object.TopLeft.Y}, "size": [2]float64{object.Width, object.Height},
            "labelPosition": treeLabel(object.LabelPosition), "labelSize": [2]int{object.LabelDimensions.Width, object.LabelDimensions.Height},
            "iconPosition": treeLabel(object.IconPosition), "fontSize": font, "layoutFontSize": object.HasLayoutFontSize(),
        })
    }
    edges := make([]treeCaptionPacket, 0, len(g.Edges))
    preserved := make([]bool, 0, len(g.Edges))
    for slot, edge := range g.Edges {
        edges = append(edges, treeCaptionPacket{
            "points": edge.Route, "columns": [2]*int{edge.SrcTableColumnIndex, edge.DstTableColumnIndex},
            "destination": slots[edge.Dst], "isCurve": edge.IsCurve,
            "labelPosition": treeLabel(edge.LabelPosition), "labelPercentage": edge.LabelPercentage,
        })
        preserved = append(preserved, start.before[slot].destination == edge.Dst && slices.Equal(start.before[slot].route, edge.Route))
    }
    expected := treeCaptionPacket{"edges": edges}
    if start.mode == "layout" { expected["objects"] = objects } else { expected["preserved"] = preserved }
    data, err := json.Marshal(treeCaptionPacket{"name": t.Name()+"/"+step, "mode": start.mode, "scenario": start.scenario, "expected": expected})
    if err != nil { t.Fatal(err) }
    fmt.Printf("TALA_AUTHORED_SQL_PORTS %s\\n", data)
}
`;
}
