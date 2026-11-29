// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use super::*;

#[derive(Deserialize)]
struct GoCase {
    name: String,
    input: SourceAuthoredEdgeScenario,
    expected: EdgeAdapterResult,
}

fn load_cases() -> Vec<GoCase> {
    serde_json::from_str(include_str!("pinned-cases.json")).unwrap()
}

fn assert_go_cases(test: &str, count: usize) {
    let cases: Vec<_> = load_cases()
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(test))
        .collect();
    assert_eq!(cases.len(), count, "{test}");
    for case in cases {
        assert_eq!(observe(case.input).unwrap(), case.expected, "{}", case.name);
    }
}

#[test]
fn source_edges_bound_route_storage_and_validate_raw_endpoints_and_metadata() {
    assert_go_cases("TestTranslateGraphBoundsAndValidatesEdges", 14);
}

#[test]
fn source_edges_validate_signed_table_columns_and_preserve_reversed_ports() {
    assert_go_cases("TestTranslateGraphBoundsSQLColumnsAndIndices", 2);
    assert_go_cases("table-edge", 2);
}

#[test]
fn source_edges_accept_only_the_actually_generated_lifeline_endpoint() {
    assert_go_cases("TestTranslateGraphAcceptsOnlyGeneratedLifelineForm", 3);
    assert_go_cases("lifeline", 1);
}

#[test]
fn rejected_edge_binding_preserves_existing_lifeline_routes_and_incidence() {
    let case = load_cases()
        .into_iter()
        .find(|case| case.name.ends_with("/canonical"))
        .unwrap();
    let input = case.input;
    let original = LayoutGraph::translate(&input.graph).unwrap();
    let mut arena = GraphArena::from_layout_graph(original);
    arena
        .apply_source_object_constraints(&input.objects, true, Cancellation::None)
        .unwrap();
    let bindings = arena
        .bind_source_authored_edges(
            &input.objects,
            &input.edges,
            &[Some(0), Some(1)],
            true,
            Cancellation::None,
        )
        .unwrap();
    assert_eq!(bindings.len(), 1);
    let old_graph = arena.ordered_graph.clone();
    let old_routes = arena.edge_routes.clone();

    assert!(matches!(
        arena.bind_source_authored_edges(
            &input.objects,
            &input.edges,
            &[Some(0), Some(1), Some(1)],
            true,
            Cancellation::None,
        ),
        Err(AuthoredEdgeError::RepeatedEdge)
    ));
    assert_eq!(arena.ordered_graph, old_graph);
    assert_eq!(arena.edge_routes, old_routes);
}
