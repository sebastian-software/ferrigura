// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::source_engine::container_direct::{Counts, compare_votes, directed_endpoints};
use std::cmp::Ordering;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: ContainerDirectScenario,
    expected: serde_json::Value,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("../testdata/decisions.json")).unwrap()
}

#[test]
fn container_direct_selection_and_preflight_match_pinned_go() {
    for case in cases() {
        let result = container_direct_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn direct_edge_votes_use_semantic_arrow_endpoints() {
    let case = cases().remove(0);
    let arena = source_fixture(&case.input.graph).unwrap();
    let mut edge = arena.ordered_graph.edges[0].clone();
    let votes = |edge: &crate::layout_graph::LayoutEdge| {
        let mut tally = Counts::default();
        tally.record(&arena, directed_endpoints(edge).unwrap());
        tally
    };
    assert_eq!(
        votes(&edge),
        Counts {
            right: 1,
            ..Counts::default()
        }
    );
    edge.source_arrow = true;
    edge.target_arrow = false;
    assert_eq!(
        votes(&edge),
        Counts {
            left: 1,
            ..Counts::default()
        }
    );
    std::mem::swap(&mut edge.from, &mut edge.to);
    edge.source_arrow = false;
    edge.target_arrow = true;
    assert_eq!(
        votes(&edge),
        Counts {
            left: 1,
            ..Counts::default()
        }
    );
}

#[test]
fn direct_vote_comparison_is_reflexive_and_preserves_ties() {
    use Direction::{Bottom, Left, Right, Top};

    let mut votes = [(Left, 2), (Top, 2), (Right, 2), (Bottom, 2)];
    for vote in votes {
        assert_eq!(compare_votes(vote, vote, Some(Right)), Ordering::Equal);
    }
    votes.sort_by(|&a, &b| compare_votes(a, b, Some(Right)));
    assert_eq!(votes, [(Right, 2), (Left, 2), (Top, 2), (Bottom, 2)]);
}

#[test]
fn direct_direction_transforms_match_the_source_cases() {
    use Direction::{Bottom, Left, Right, Top};
    for (direction, [right, bottom, left, top], axes) in [
        (Some(Right), [0, 0, 0, 0], [false, false]),
        (Some(Right), [1, 0, 0, 0], [false, false]),
        (Some(Left), [1, 0, 0, 0], [true, false]),
        (Some(Top), [0, 1, 0, 0], [false, true]),
        (Some(Bottom), [0, 0, 0, 1], [false, true]),
        (Some(Right), [0, 0, 2, 1], [true, true]),
        (Some(Right), [1, 0, 1, 1], [false, true]),
        (Some(Bottom), [0, 1, 1, 0], [true, false]),
        (None, [0, 1, 1, 0], [true, false]),
    ] {
        assert_eq!(
            Counts {
                right,
                bottom,
                left,
                top
            }
            .transforms_to(direction),
            axes
        );
    }
}

fn mirrored_cases() -> Vec<Case> {
    serde_json::from_str(include_str!("../testdata/mirrors.json")).unwrap()
}

#[test]
fn source_mirror_geometry_and_atomicity_match_pinned_go() {
    for case in mirrored_cases() {
        let result = container_direct_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn mirror_cancellation_during_reachability_precedes_mutation() {
    let case = mirrored_cases()
        .into_iter()
        .find(|case| case.name == "mirror-cancel-during-reachability")
        .unwrap();
    let actual = serde_json::to_value(container_direct_checkpoint(case.input).unwrap()).unwrap();
    let positions = actual["origins"].as_array().unwrap();
    assert_eq!(actual["failure"], "cancelled");
    assert_eq!(actual["polls"], 2);
    assert_eq!(positions.len(), 130);
    for (index, point) in positions.iter().enumerate() {
        assert_eq!(point["x"].as_f64(), Some(index as f64 * 20.0));
        assert_eq!(point["y"].as_f64(), Some(0.0));
    }
}

#[test]
fn mirror_cancellation_after_body_or_tree_mutation_restores_both() {
    // For this graph Go's reachability and snapshot guards have four polls;
    // poll 5 checks immediately after body mutation and poll 6 after the tree.
    for poll in [5, 6] {
        let name = format!("mirror-tree-cancellation-{poll}");
        let case = mirrored_cases()
            .into_iter()
            .find(|case| case.name == name)
            .unwrap();
        let actual =
            serde_json::to_value(container_direct_checkpoint(case.input).unwrap()).unwrap();
        assert_eq!(actual["failure"], "cancelled");
        assert_eq!(actual["polls"], poll);
        assert_eq!(
            actual["origins"],
            serde_json::json!([{ "x":25.0, "y":40.0 }])
        );
        assert_eq!(actual["treeDirections"], serde_json::json!(["Right"]));
    }
}
