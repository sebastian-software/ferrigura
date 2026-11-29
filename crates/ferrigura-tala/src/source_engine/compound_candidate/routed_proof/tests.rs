// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/compound_interior_routes_test.go.

use super::*;
use crate::Point;
use crate::layout_graph::geometry::source_box_overlaps_line;

#[derive(Deserialize)]
struct Reference {
    name: String,
    input: RoutedCompoundScenario,
    expected: Outcome,
}

fn replay(name: &str, cancel: CancelPoint) -> (GraphArena, Outcome) {
    let cases: Vec<Reference> =
        serde_json::from_str(include_str!("../pinned-routed-compound.json")).unwrap();
    let case = cases
        .into_iter()
        .find(|case| case.name == name && case.input.cancel == cancel)
        .unwrap();
    let original = case.input.input.clone().decode().unwrap();
    let actual = observe(case.input).unwrap();
    assert_eq!(actual, case.expected, "{name}");
    assert!(actual.input_intact && actual.selected_intact);
    (original, actual)
}

fn translated(point: Point, delta: Point) -> Point {
    Point {
        x: point.x + delta.x,
        y: point.y + delta.y,
    }
}

fn displacement(first: &GraphArena, second: &GraphArena) -> Point {
    let first = first.node_state[1].top_left.unwrap();
    let second = second.node_state[1].top_left.unwrap();
    Point {
        x: second.x - first.x,
        y: second.y - first.y,
    }
}

fn route_matches_translation(
    first: &GraphArena,
    second: &GraphArena,
    edge: usize,
    delta: Point,
) -> bool {
    let original = &first.edge_routes[&edge];
    let after = &second.edge_routes[&edge];
    original
        .iter()
        .copied()
        .map(|point| translated(point, delta))
        .eq(after.iter().copied())
}

fn require_attached(graph: &GraphArena, edge: usize) {
    let route = &graph.edge_routes[&edge];
    assert!(route.len() >= 2);
    let edge = &graph.ordered_graph.edges[edge];
    for (node, point) in [(edge.from, route[0]), (edge.to, route[route.len() - 1])] {
        let body = graph.source_label_host(node).unwrap().outer;
        let [right, bottom] = [body.x + body.width, body.y + body.height];
        assert!((body.x..=right).contains(&point.x) && (body.y..=bottom).contains(&point.y));
        assert!(point.x == body.x || point.x == right || point.y == body.y || point.y == bottom);
    }
}

#[test]
fn compound_candidate_retains_the_rigid_bus_nested_route_and_self_loop() {
    let (original, outcome) = replay("ordinary", CancelPoint::Never);
    let after = outcome.candidate.unwrap().decode().unwrap();
    let delta = displacement(&original, &after);
    assert_ne!(delta, Point { x: 0.0, y: 0.0 });
    for edge in 0..4 {
        assert!(route_matches_translation(&original, &after, edge, delta));
        require_attached(&after, edge);
        assert_eq!(
            after.ordered_graph.edges[edge].is_curve,
            original.ordered_graph.edges[edge].is_curve
        );
        if edge != 0 {
            assert_eq!(
                after.source_route_label_top_left(edge).unwrap().unwrap(),
                translated(
                    original.source_route_label_top_left(edge).unwrap().unwrap(),
                    delta
                )
            );
        }
    }
    for endpoint in 0..2 {
        let before = original
            .source_terminal_caption_box(2, endpoint)
            .unwrap()
            .unwrap();
        let moved = after
            .source_terminal_caption_box(2, endpoint)
            .unwrap()
            .unwrap();
        assert_eq!([moved.x, moved.y], [before.x + delta.x, before.y + delta.y]);
        assert_eq!([moved.width, moved.height], [before.width, before.height]);
    }
    for edge in 4..6 {
        require_attached(&after, edge);
        assert!(!route_matches_translation(&original, &after, edge, delta));
    }
    for slot in 3..9 {
        assert_eq!(
            after.node_state[slot].top_left.unwrap(),
            translated(original.node_state[slot].top_left.unwrap(), delta)
        );
        let body = &original.ordered_graph.nodes[slot];
        let moved = &after.ordered_graph.nodes[slot];
        assert_eq!([moved.width, moved.height], [body.width, body.height]);
        assert_eq!(
            after.directions(after.root()).get(&Some(slot)),
            original.directions(original.root()).get(&Some(slot))
        );
    }
    let first = WireSnapshot::read(&after).unwrap();
    let (again, _) = run_compound(&original, 0).unwrap();
    assert_eq!(again.candidate, Some(first));
}

#[test]
fn compound_candidate_keeps_the_selected_route_for_each_unsafe_interior() {
    for name in [
        "incomplete",
        "detached",
        "escaped",
        "subpixel-escape",
        "escaped-curve-control",
        "escaped-label",
    ] {
        let (original, outcome) = replay(name, CancelPoint::Never);
        let selected = outcome.selected.unwrap().decode().unwrap();
        let after = outcome.candidate.unwrap().decode().unwrap();
        assert!(
            !route_matches_translation(&original, &after, 0, displacement(&original, &after)),
            "{name}"
        );
        assert!(
            route_matches_translation(&selected, &after, 0, displacement(&selected, &after)),
            "{name}"
        );
        assert_eq!(
            after.ordered_graph.edges[0].is_curve,
            selected.ordered_graph.edges[0].is_curve
        );
        require_attached(&after, 0);
    }
}

#[test]
fn compound_candidate_retains_enclosed_bezier_routes_and_zero_edge_ids() {
    for name in ["enclosed-curve", "unassigned-ids"] {
        let (original, outcome) = replay(name, CancelPoint::Never);
        let after = outcome.candidate.unwrap().decode().unwrap();
        let delta = displacement(&original, &after);
        assert!(after.ordered_graph.edges[2].is_curve);
        for edge in 0..4 {
            let before = &original.ordered_graph.edges[edge];
            let moved = &after.ordered_graph.edges[edge];
            assert_eq!(
                (moved.from, moved.to, moved.id),
                (before.from, before.to, before.id)
            );
            assert_eq!(moved.is_curve, before.is_curve);
            assert!(route_matches_translation(&original, &after, edge, delta));
        }
    }
}

#[test]
fn compound_candidate_reconsiders_node_labels_at_rerouted_ports() {
    let (original, outcome) = replay("fixed-decorations", CancelPoint::Never);
    let after = outcome.candidate.unwrap().decode().unwrap();
    let outline = after
        .source_label_host(3)
        .unwrap()
        .caption_box(after.label_position(3).unwrap(), [50.0, 12.0]);
    for edge in 4..6 {
        for segment in after.edge_routes[&edge].windows(2) {
            assert!(!source_box_overlaps_line(
                outline, segment[0], segment[1], 0.0
            ));
        }
    }
    assert_eq!(after.label_position(7), original.label_position(7));
    assert_eq!(after.icon_position(7), original.icon_position(7));
    let body = &after.ordered_graph.nodes[7].packing_decoration;
    assert!(body.label_position_fixed && body.icon_position_fixed);
}

#[test]
fn canceled_compound_candidate_preserves_its_routed_input() {
    let (_, outcome) = replay("ordinary", CancelPoint::Start);
    assert!(outcome.cancelled && outcome.candidate.is_none());
}

#[test]
fn midflight_compound_cancellation_keeps_the_routed_input_at_every_sample() {
    for point in [
        CancelPoint::FirstThird,
        CancelPoint::SecondThird,
        CancelPoint::BeforeLast,
    ] {
        let (_, outcome) = replay("ordinary", point);
        assert!(outcome.cancelled && outcome.candidate.is_none());
    }
}
