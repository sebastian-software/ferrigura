// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/{routing/edge_routing_stage_resource,engine/edge_routing_stage_atomicity}_test.go.

use serde_json::Value;

use super::*;
use crate::Point;
use crate::label_geometry::{CaptionAlignment::Far, CaptionPosition::Bottom};
use crate::layout_graph::Label;
use crate::layout_graph::source_views::{
    EdgeEndpointLabels, EdgeLabelState, SplitOptions, tests::arena,
};
use crate::route_output::Anchor;

mod existing_routes;
mod readiness;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SourceGraphRoutingScenario,
    expected: Value,
}

fn captures() -> Vec<Case> {
    serde_json::from_str(include_str!("testdata/named.json")).unwrap()
}

fn check_fixture(case: Case) {
    let actual = serde_json::to_value(observe(case.input).unwrap()).unwrap();
    assert_eq!(actual, case.expected, "{}", case.name);
}

fn check_named(name: &str) {
    check_fixture(
        captures()
            .into_iter()
            .find(|case| case.name == name)
            .unwrap(),
    );
}

fn check_prefix(prefix: &str, amount: usize) {
    let fixtures = captures()
        .into_iter()
        .filter(|case| case.name.starts_with(prefix))
        .collect::<Vec<_>>();
    assert_eq!(fixtures.len(), amount);
    for case in fixtures {
        check_fixture(case);
    }
}

#[test]
fn source_route_graph_rejects_endpoints_outside_root_before_fast_path() {
    check_prefix("outside source", 2);
    check_prefix("outside target", 2);
}

#[test]
fn source_route_graph_rejects_one_point_captions_before_bounding_boxes() {
    check_prefix("one-point route with caption", 3);
}

#[test]
fn source_route_graph_rejects_non_edge_label_positions_before_bounding_boxes() {
    use crate::layout_graph::source_views::route_stage::graph::GraphRouteObservers;

    let mut source = arena(2, &[[0, 1]]);
    let root = source.root();
    source.node_state[1].top_left.as_mut().unwrap().x = 100.0;
    let points = vec![Point { x: 10.0, y: 5.0 }, Point { x: 100.0, y: 5.0 }];
    source.edge_routes.insert(0, points.clone());
    let graph =
        GraphArena::marshal_source_graph(Some((&source, root)), Some(Cancellation::None)).unwrap();
    for kind in ["label", "sourceArrowheadLabel", "targetArrowheadLabel"] {
        let mut graph: Value = serde_json::from_slice(&graph).unwrap();
        graph["edges"][0][kind] = serde_json::json!({
            "Position": "OUTSIDE_LEFT_TOP",
            "Width": 30.0,
            "Height": 12.0,
        });
        let bytes = serde_json::to_vec(&graph).unwrap();
        GraphArena::unmarshal_source_graph(&bytes, Some(&mut source), Some(Cancellation::None))
            .unwrap();
        let before =
            GraphArena::marshal_source_graph(Some((&source, root)), Some(Cancellation::None))
                .unwrap();
        let backing = source.edge_routes[&0].as_ptr();
        let mut complete = false;
        assert_eq!(
            source.route_source_graph_components(
                root,
                SourceGraphRoute {
                    force_reroute: false,
                    previously_completed: false
                },
                Cancellation::None,
                GraphRouteObservers {
                    routing_completed: Some(&mut || complete = true),
                    ..GraphRouteObservers::default()
                },
            ),
            Err(Error::InvalidGraph),
            "{kind}",
        );
        assert!(!complete);
        assert_eq!(source.edge_routes[&0], points);
        assert_eq!(source.edge_routes[&0].as_ptr(), backing);
        assert_eq!(
            GraphArena::marshal_source_graph(Some((&source, root)), Some(Cancellation::None))
                .unwrap(),
            before,
        );
    }
}

#[test]
fn source_route_graph_rejects_an_exhausted_aggregate_before_obstruction_discovery_finishes() {
    check_named("bounded obstruction scan shares the route guard");
}

#[test]
fn source_route_graph_restores_near_only_external_owner_on_all_exits() {
    check_prefix("near-only", 3);
}

#[test]
fn source_route_graph_notifies_completion_before_the_last_poll() {
    check_named("completed fast path cancellation after completion observer");
    check_named("final completion cancellation restores published subgraphs");
}

#[test]
fn source_route_graph_restores_route_backing_after_observer_error_or_interruption() {
    check_named("first observer error rolls back retried routes");
    check_named("second observer error rolls back both components");
    check_prefix("post-route", 2);
}

const ROUTING_SPLIT: SplitOptions = SplitOptions {
    include_containers: true,
    include_nears: true,
    traverse_trees: false,
};

#[test]
fn source_edge_routing_split_consumes_enclosing_stage_aggregate() {
    let mut source = arena(2, &[]);
    let root = source.root();
    source.view_mut(root).nodes.truncate(1);
    source
        .containers_mut(root)
        .get_mut(&None)
        .unwrap()
        .truncate(1);
    source.node_state[1].graph = None;
    source.node_state[0].nears.insert(1);
    let mut work = SourceRouteGuard::new(Cancellation::None, 1).unwrap();
    let result = source.split_subgraphs_tracked(root, ROUTING_SPLIT, &mut work);
    assert!(matches!(
        result.map_err(crate::layout_graph::source_views::SplitError::into_layout_error),
        Err(Error::WorkLimit)
    ));
    assert_eq!(source.node_state[1].graph, None);
    assert_eq!(work.used(), 1);
}

#[test]
fn source_edge_routing_split_charges_every_top_level_node_scan() {
    let mut source = arena(1, &[]);
    let root = source.root();
    let mut work = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let (components, ownership) = source
        .split_subgraphs_tracked(root, ROUTING_SPLIT, &mut work)
        .unwrap();
    assert_eq!(work.used(), 6);
    assert_eq!(components.len(), 1);
    ownership.restore(&mut source);
    assert_eq!(source.node_state[0].graph, Some(root));
}

#[test]
fn source_route_stage_bounds_match_legacy_with_exact_aggregate_charge() {
    let sequence = [0_u32, 1, 2, 3, 4, 5, 6, 7];
    let mut source = arena(sequence.len(), &[[0, 7]]);
    let root = source.root();
    for value in sequence {
        let index = value as usize;
        let size = f64::from(value);
        let node = &mut source.ordered_graph.nodes[index];
        node.width = 20.0 + size;
        node.height = 15.0 + size;
        node.label = Some(caption(60.0 + size, 15.0));
        node.packing_decoration.label_position = Some(Bottom(Far));
        node.packing_decoration.label_position_fixed = true;
        source.node_state[index].top_left = Some(Point {
            x: 40.0 * size,
            y: 30.0 * f64::from(value % 3),
        });
    }
    source.edge_routes.insert(
        0,
        vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 25.0, y: -50.0 },
            Point { x: 100.0, y: -50.0 },
            Point { x: 300.0, y: 60.0 },
        ],
    );
    source.ordered_graph.edges[0].label = Some(caption(35.0, 12.0));
    source.edge_labels.insert(0, center_caption());
    source.edge_endpoint_labels.insert(
        0,
        endpoint_captions([Some([20.0, 10.0]), Some([22.0, 11.0])]),
    );
    let expected = source.source_graph_bounds(root, true).unwrap();
    // Direct pinned routeStageGraphBoundingBox on the same positioned record.
    assert_eq!(
        expected,
        [Point { x: -50.0, y: -50.0 }, Point { x: 307.0, y: 107.0 },]
    );
    let required = 3 * 8 + 1 + 1 + (1 + 2 + 3 + 3) * 4;
    for limit in [u64::MAX, required] {
        let mut work = SourceRouteGuard::new(Cancellation::None, limit).unwrap();
        assert_eq!(
            source
                .source_route_stage_bounding_box(root, &mut work)
                .unwrap(),
            expected
        );
        assert_eq!(work.used(), required);
    }
    let mut work = SourceRouteGuard::new(Cancellation::None, required - 1).unwrap();
    assert!(matches!(
        source.source_route_stage_bounding_box(root, &mut work),
        Err(Error::WorkLimit)
    ));
}

#[test]
fn source_route_stage_bounds_charge_center_and_each_arrowhead_label_scan() {
    let mut source = arena(2, &[[0, 1]]);
    let root = source.root();
    source.node_state[1].top_left = Some(Point { x: 100.0, y: 0.0 });
    source.edge_routes.insert(
        0,
        vec![
            Point { x: 10.0, y: 5.0 },
            Point { x: 25.0, y: -20.0 },
            Point { x: 50.0, y: -20.0 },
            Point { x: 75.0, y: 5.0 },
            Point { x: 100.0, y: 5.0 },
        ],
    );
    let usage = |source: &GraphArena| {
        let mut work = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        source
            .source_route_stage_bounding_box(root, &mut work)
            .unwrap();
        work.used()
    };
    let baseline = usage(&source);
    source.ordered_graph.edges[0].label = Some(caption(30.0, 12.0));
    source.edge_labels.insert(0, center_caption());
    assert_eq!(usage(&source) - baseline, 2 * 5);
    source.ordered_graph.edges[0].label = None;
    for endpoint in 0..2 {
        let mut size = [None; 2];
        size[endpoint] = Some([20.0, 10.0]);
        source
            .edge_endpoint_labels
            .insert(0, endpoint_captions(size));
        assert_eq!(usage(&source) - baseline, 3 * 5);
    }
}

fn caption(width: f64, height: f64) -> Label {
    Label {
        text: String::new(),
        width,
        height,
    }
}

fn center_caption() -> EdgeLabelState {
    EdgeLabelState {
        anchor: Some(Anchor::UnlockedMiddle),
        percentage: 0.0,
        fixed: false,
    }
}

fn endpoint_captions(size: [Option<[f64; 2]>; 2]) -> EdgeEndpointLabels {
    EdgeEndpointLabels::from_authored(size, None, [None, None])
}
