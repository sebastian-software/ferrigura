// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use std::cell::Cell;

use super::*;
use crate::limits::CancelReason;

#[derive(Deserialize)]
struct GoCase {
    name: String,
    scenario: AuthoredPositionedScenario,
    expected: RouteObservation,
}

fn load_case(name: &str) -> GoCase {
    let cases: Vec<GoCase> = serde_json::from_str(include_str!("pinned-cases.json")).unwrap();
    cases.into_iter().find(|case| case.name == name).unwrap()
}

fn assert_case(name: &str) {
    let GoCase {
        scenario, expected, ..
    } = load_case(name);
    assert_eq!(observe(scenario).unwrap(), expected, "{name}");
}

#[test]
fn positioned_authored_routing_preserves_the_unselected_lifeline_destination() {
    assert_case("TestRouteEdgesPreservesUnselectedLifelineDestination");
    assert_case("lifeline/unselected-while-changing-selected");
    assert_case("lifeline/selected-attaches");
}

#[test]
fn positioned_authored_routing_preserves_sql_ports_in_both_directions() {
    assert_case("TestRouteEdgesPreservesSelectedSQLTableRowPorts");
    assert_case("table/reversed");
}

#[test]
fn positioned_authored_routing_checks_cancellation_before_publishing_the_patch() {
    let name = "lifeline/unselected-while-changing-selected";
    let AuthoredPositionedScenario {
        input: mut successful,
        requested,
    } = load_case(name).scenario;
    let polls = Cell::new(0);
    let count = || {
        polls.set(polls.get() + 1);
        None
    };
    successful
        .route_selected(&requested, Cancellation::Poll(&count))
        .unwrap();
    let final_poll = polls.get();
    assert!(final_poll > 1);

    let AuthoredPositionedScenario {
        mut input,
        requested,
        ..
    } = load_case(name).scenario;
    let originals: Vec<_> = (0..input.edges.len())
        .map(|slot| input.edge_route(slot))
        .collect();
    let storage: Vec<_> = input
        .edges
        .iter()
        .map(AuthoredEdge::authored_storage_identity)
        .collect();
    assert_ne!(successful.edge_route(requested[0]), originals[requested[0]]);
    polls.set(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == final_poll).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        input.route_selected(&requested, Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), final_poll);
    for (slot, edge) in input.edges.iter().enumerate() {
        assert_eq!(input.edge_route(slot), originals[slot]);
        assert_eq!(edge.authored_storage_identity(), storage[slot]);
    }
}

#[test]
fn positioned_authored_routing_preserves_handles_across_fnv_collisions() {
    let name = "TestRouteEdgesAppliesGraphsWithEdgeHashCollisions";
    assert_case(name);
    let AuthoredPositionedScenario {
        mut input,
        requested,
    } = load_case(name).scenario;
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input.graph).unwrap());
    arena
        .bind_source_authored_edges(
            &input.objects,
            &input.edges,
            input.edge_order.as_ref().unwrap(),
            true,
            Cancellation::None,
        )
        .unwrap();
    assert_eq!(
        arena
            .ordered_graph
            .edges
            .iter()
            .map(|edge| edge.id)
            .collect::<Vec<_>>(),
        [4_294_967_296, 4_294_967_297],
    );
    let objects: Vec<_> = input.objects.iter().map(std::ptr::from_ref).collect();
    let edges: Vec<_> = input.edges.iter().map(std::ptr::from_ref).collect();
    input
        .route_selected(&requested, Cancellation::None)
        .unwrap();
    assert_eq!(
        input
            .objects
            .iter()
            .map(std::ptr::from_ref)
            .collect::<Vec<_>>(),
        objects
    );
    assert_eq!(
        input
            .edges
            .iter()
            .map(std::ptr::from_ref)
            .collect::<Vec<_>>(),
        edges
    );
    assert_eq!(input.edge_order.unwrap(), [Some(0), Some(1)]);
}

#[test]
fn authored_route_patch_normalizes_an_empty_edge_inventory() {
    let mut input: AuthoredPositionedGraph = serde_json::from_value(serde_json::json!({
        "graph": {"nodes": [], "edges": []},
        "objects": [],
        "edges": [],
        "edgeOrder": [],
    }))
    .unwrap();
    let patch = RoutePatch::prepare(vec![], vec![], &HashMap::new(), Cancellation::None).unwrap();
    assert_eq!(input.edge_order.as_deref(), Some([].as_slice()));
    patch.commit(&mut input, Cancellation::None).unwrap();
    assert_eq!(input.edge_order, None);
}

#[test]
fn authored_route_patch_updates_only_the_routed_handle_and_keeps_label_dimensions() {
    use crate::Point;
    use crate::layout_graph::source_views::EdgeLabelState;
    use crate::positioned_routes::source_positioned_projection;
    use crate::route_output::Anchor;

    let mut input: AuthoredPositionedGraph = serde_json::from_value(serde_json::json!({
        "graph": {
            "nodes": [
                {"id": "a", "shape": "rect", "width": 100, "height": 60, "isGroup": false, "label": "", "labelWidth": 0, "labelHeight": 0},
                {"id": "b", "shape": "rect", "width": 100, "height": 60, "isGroup": false, "label": "", "labelWidth": 0, "labelHeight": 0},
            ],
            "edges": [
                {"id": "0", "source": "a", "target": "b", "sourceArrow": true, "targetArrow": false, "label": "", "labelWidth": 0, "labelHeight": 0},
                {"id": "1", "source": "a", "target": "b", "sourceArrow": false, "targetArrow": false, "label": "", "labelWidth": 0, "labelHeight": 0},
            ],
        },
        "objects": [{"id": "a"}, {"id": "b"}],
        "edges": [
            {
                "from": {"kind": "object", "slot": 0}, "to": {"kind": "object", "slot": 1},
                "arrows": [true, false], "labelSize": [11, 12],
                "route": [[110, 50], [250, 50]],
            },
            {
                "from": {"kind": "object", "slot": 0}, "to": {"kind": "object", "slot": 1},
                "index": 1, "label": "unselected", "labelSize": [21, 22], "labelPosition": 12, "labelPercentage": 0.6,
                "route": [[12, 34], [56, 78]], "isCurve": true,
            },
        ],
        "edgeOrder": [0, 1],
    })).unwrap();
    let pointers: Vec<_> = input.edges.iter().map(std::ptr::from_ref).collect();
    let untouched = input.edges[1].authored_storage_identity();
    let untouched_state = input.edge_route(1).unwrap();

    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input.graph).unwrap());
    let original_points = vec![Point { x: 10.0, y: 20.0 }, Point { x: 30.0, y: 40.0 }];
    arena.edge_routes.insert(0, original_points.clone());
    arena.ordered_graph.edges[0].is_curve = true;
    arena.edge_labels.insert(
        0,
        EdgeLabelState {
            anchor: Some(Anchor::OutsideTopLeft),
            percentage: 0.25,
            fixed: false,
        },
    );
    let guard = WorkGuard::new(Cancellation::None, "RouteEdges", i64::MAX).unwrap();
    let updates = source_positioned_projection(&mut arena, &[0], &[0, 1], &guard).unwrap();
    let patch =
        RoutePatch::prepare(vec![0, 1], updates, &HashMap::new(), Cancellation::None).unwrap();
    patch.commit(&mut input, Cancellation::None).unwrap();
    let routed = input.edge_route(0).unwrap();
    assert!(routed.is_curve);
    assert_eq!(
        routed.points,
        [Some(original_points[1]), Some(original_points[0])]
    );
    assert_eq!(routed.label_percentage, Some(0.75));
    assert_eq!(routed.label_position, Some(12));
    assert_eq!(input.edges[0].source_label_size(), [11, 12]);
    assert_eq!(input.edges[1].source_label_size(), [21, 22]);
    assert_eq!(input.edge_route(1).unwrap(), untouched_state);
    assert_eq!(input.edges[1].authored_storage_identity(), untouched);
    assert_eq!(
        input
            .edges
            .iter()
            .map(std::ptr::from_ref)
            .collect::<Vec<_>>(),
        pointers
    );
    assert_eq!(input.edge_order.unwrap(), [Some(0), Some(1)]);
}

#[test]
fn authored_route_failures_prefer_the_actual_cancellation_signal() {
    let error = Error::InternalInvariant("route test");
    assert_eq!(prefer_context_error(Cancellation::None, error), error);
    let canceled = || Some(CancelReason::Cancelled);
    assert_eq!(
        prefer_context_error(Cancellation::Poll(&canceled), error),
        Error::Cancelled
    );
}
