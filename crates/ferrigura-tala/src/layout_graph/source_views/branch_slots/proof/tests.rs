// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, sibling_order_test.go and hierarchy_sibling_order_test.go.

use std::collections::HashSet;

use serde_json::Value;

use super::*;

#[derive(Deserialize)]
struct Witness {
    name: String,
    input: SourceBranchSlotsScenario,
    expected: Value,
}

fn witness(name: &str) -> Witness {
    let cases: Vec<Witness> = serde_json::from_str(include_str!("../testdata/named.json")).unwrap();
    cases.into_iter().find(|case| case.name == name).unwrap()
}

fn compare(case: Witness) -> Drawing {
    let actual = observe(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        case.expected,
        "{}",
        case.name
    );
    actual
}

fn number(raw: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(raw, 16).unwrap())
}

fn owners(drawing: &Drawing) -> Vec<Option<usize>> {
    drawing
        .routes
        .iter()
        .map(|route| route.original_edge)
        .collect()
}

#[test]
fn source_branch_slots_keep_source_arrow_path_direction() {
    let drawing = compare(witness("a-and-c-reassign"));
    assert_eq!(owners(&drawing), [Some(2), Some(1), Some(0)]);
    let authored_reverse = compare(witness("read-authored-order"));
    assert_eq!(owners(&authored_reverse), [Some(0), Some(1), Some(2)]);
}

#[test]
fn source_branch_slots_follow_the_authored_order_on_each_rank_axis() {
    for (direction, coordinate) in [("down", 0), ("up", 0), ("left", 1), ("right", 1)] {
        for branches in [2, 12] {
            let case = witness(&format!("rank-{direction}-{branches}"));
            let members = case
                .input
                .authored_order
                .iter()
                .copied()
                .skip(1)
                .collect::<Vec<_>>();
            let drawing = compare(case);
            let positions = members
                .into_iter()
                .map(|slot| number(&drawing.positions[slot].0.as_ref().unwrap()[coordinate]))
                .collect::<Vec<_>>();
            assert!(positions.is_sorted_by(|a, b| a < b));
        }
    }
}

#[test]
fn source_branch_slots_preserve_the_complete_routed_geometry() {
    for name in [
        "split-rejoin-false",
        "split-rejoin-true",
        "detached-legend-false",
        "detached-legend-true",
        "fanin-arrow-label-false",
        "fanin-arrow-label-true",
        "live-selected-down",
        "live-selected-left",
    ] {
        let drawing = compare(witness(name));
        let owners = owners(&drawing).into_iter().collect::<HashSet<_>>();
        assert_eq!(
            owners,
            (0..drawing.routes.len()).map(Some).collect::<HashSet<_>>()
        );
        if name.starts_with("fanin-arrow-label") {
            assert_eq!(drawing.routes[0].original_edge, Some(0));
        }
    }
}

#[test]
fn source_branch_slots_keep_authored_objects_and_edges_attached_after_swapping() {
    for size in [8, 9] {
        let name = format!("authored-objects-and-edges-{size}");
        compare(witness(&name));
        let Prepared {
            authored,
            mut selected,
            presentation,
            ..
        } = prepare(witness(&name).input).unwrap();
        for (slot, node) in selected.ordered_graph.nodes.iter_mut().enumerate() {
            if let Some(label) = &mut node.label {
                label.text = format!("Team {slot}");
            }
        }
        for (slot, metadata) in &mut selected.edge_route_metadata {
            metadata.appearance.stroke = Some(format!("#{slot:06x}"));
        }
        let graph = selected.ordered_graph.clone();
        let styling = selected.edge_route_metadata.clone();
        selected
            .order_branch_slots(&authored, &presentation, Cancellation::None)
            .unwrap();
        assert_eq!(selected.ordered_graph, graph);
        assert_eq!(selected.edge_route_metadata, styling);
        for (slot, edge) in selected.ordered_graph.edges.iter().enumerate() {
            let route = &selected.edge_routes[&slot];
            for (node, point) in [(edge.from, route.first()), (edge.to, route.last())] {
                let position = selected.node_state[node].top_left.unwrap();
                let body = &selected.ordered_graph.nodes[node];
                let point = point.unwrap();
                assert!((position.x..=position.x + body.width).contains(&point.x));
                assert!((position.y..=position.y + body.height).contains(&point.y));
                assert!(
                    point.x == position.x
                        || point.x == position.x + body.width
                        || point.y == position.y
                        || point.y == position.y + body.height
                );
            }
        }
    }
}

#[test]
fn source_branch_slot_final_poll_sees_the_already_reassigned_internal_drawing() {
    let finished = compare(witness("single-group-complete"));
    let cancelled = compare(witness("single-group-cancel-13"));
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.positions, finished.positions);
    assert_eq!(owners(&cancelled), owners(&finished));
    for cutoff in 1..finished.polls {
        let mut case = witness("single-group-complete");
        case.input.cancel_at = cutoff;
        let paused = observe(case.input).unwrap();
        assert_eq!(paused.status, "cancelled");
        assert_eq!(paused.polls, cutoff);
        assert_eq!(owners(&paused), [Some(0), Some(1), Some(2)]);
    }
}
