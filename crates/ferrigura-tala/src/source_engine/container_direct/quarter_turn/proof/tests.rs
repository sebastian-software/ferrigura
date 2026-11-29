// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::source_engine::container_direct::directed_endpoints;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: QuarterTurnScenario,
    expected: Capture,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("../testdata/orientations.json")).unwrap()
}

fn named_case(name: &str) -> Case {
    cases().into_iter().find(|case| case.name == name).unwrap()
}

fn match_named_case(case: Case) -> Capture {
    let actual = serde_json::to_value(quarter_turn_checkpoint(case.input).unwrap()).unwrap();
    assert_eq!(
        actual,
        serde_json::to_value(&case.expected).unwrap(),
        "{}",
        case.name
    );
    serde_json::from_value(actual).unwrap()
}

#[test]
fn quarter_turn_application_and_rollback_match_go_at_compaction_boundaries() {
    for case in cases() {
        let actual = quarter_turn_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(case.expected).unwrap(),
            "{}",
            case.name
        );
    }
}

#[test]
fn container_orientation_follows_surrounding_flow() {
    for case in cases()
        .into_iter()
        .filter(|case| case.name.starts_with("vertical-quarter-turn"))
    {
        let scope = source_fixture(&case.input.graph).unwrap();
        let root = case.input.root.unwrap();
        let direction = case
            .input
            .directions
            .iter()
            .find(|(owner, _)| owner.is_none())
            .unwrap()
            .1;
        let edges = case.input.local_edges.clone();
        assert!(
            case.input
                .transitions
                .iter()
                .all(|axis| axis.before == axis.after)
        );
        let actual = serde_json::to_value(quarter_turn_checkpoint(case.input).unwrap()).unwrap();
        assert_eq!(actual["turned"], true);
        let center_y = |slot: usize| {
            let y = actual["origins"][slot]["y"].as_f64().unwrap();
            let height = actual["sizes"][slot][1].as_f64().unwrap();
            y + height / 2.0
        };
        for edge in edges {
            let [from, to] = directed_endpoints(&scope.ordered_graph.edges[edge]).unwrap();
            if direction == Direction::Bottom {
                assert!(center_y(to) > center_y(from));
            } else {
                assert!(center_y(to) < center_y(from));
            }
        }
        for &node in &scope.view(scope.root()).nodes {
            assert_eq!(actual["sizes"][node], serde_json::json!([100.0, 60.0]));
        }
        assert_eq!(actual["cell"].as_f64(), Some(100.0));
        assert_eq!(
            actual["sizes"][root],
            serde_json::json!([30_000.0, 30_000.0])
        );
    }
}

#[test]
fn container_orientation_leaves_unsupported_or_aligned_interiors_unchanged() {
    let unsupported = [
        "already-down",
        "already-up",
        "no-internal-edges",
        "surrounding-left",
        "surrounding-right",
        "local-direction",
        "fixed",
        "loop-envelope",
        "boundary-near",
        "ancestor-obstacle",
        "parallel-boundary",
        "inbound-boundary",
    ];
    for name in unsupported {
        let case = cases().into_iter().find(|case| case.name == name).unwrap();
        let source = source_fixture(&case.input.graph).unwrap();
        assert!(case.input.transitions.is_empty());
        let actual = serde_json::to_value(quarter_turn_checkpoint(case.input).unwrap()).unwrap();
        assert_eq!(actual["turned"], false);
        assert_eq!(
            actual["origins"],
            serde_json::to_value(origins(&source)).unwrap()
        );
        for (slot, node) in source.ordered_graph.nodes.iter().enumerate() {
            assert_eq!(
                actual["sizes"][slot],
                serde_json::json!([node.width, node.height])
            );
        }
    }
}

#[test]
fn quarter_turn_exercises_a_real_compaction_expansion() {
    let case = cases()
        .into_iter()
        .find(|case| case.name == "upright-boxes-require-real-axis-expansion")
        .unwrap();
    assert!(
        case.input
            .transitions
            .iter()
            .any(|axis| axis.before != axis.after)
    );
    let result = quarter_turn_checkpoint(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::to_value(case.expected).unwrap()
    );
}

#[test]
fn canceled_container_turn_restores_mutated_cluster_and_node_geometry() {
    let actual = match_named_case(named_case("cancel-turned-cluster"));
    assert!(matches!(actual.failure, Some(Failure::Cancelled)));
    assert!(actual.maximum_cluster_width.unwrap() > 0.0);
    assert_eq!(actual.restored_storage, Some(true));
    assert_eq!(
        actual.clusters,
        [(Some(Arrangement::Column), Some(Arrangement::Column), 20.0)]
    );
    assert_eq!(actual.cell, 100.0);
}

#[test]
fn oversized_container_turn_retains_the_original_cluster_and_node_geometry() {
    let actual = match_named_case(named_case("oversized-turned-cluster"));
    assert!(actual.failure.is_none());
    assert!(actual.maximum_cluster_width.unwrap() > super::super::MAX_GRAPH_SIZE);
    assert_eq!(actual.restored_storage, Some(true));
    assert_eq!(
        actual.clusters,
        [(Some(Arrangement::Column), Some(Arrangement::Column), 20.0)]
    );
    assert_eq!(actual.cell, 100.0);
}

#[test]
fn container_turn_rejects_a_cluster_that_only_fits_without_container_padding() {
    let actual = match_named_case(named_case("container-padding-overflow"));
    assert!(actual.failure.is_none());
    let width = actual.maximum_cluster_width.unwrap();
    assert_eq!(width, 29_920.0);
    assert!(width < super::super::MAX_GRAPH_SIZE);
    assert!(!actual.turned);
    assert_eq!(actual.restored_storage, Some(true));
    assert_eq!(
        actual.clusters,
        [(Some(Arrangement::Column), Some(Arrangement::Column), 20.0)]
    );
}

#[test]
fn container_turn_accepts_two_destinations_and_local_nears() {
    let actual = match_named_case(named_case("two-destinations-and-internal-nears"));
    assert!(actual.turned);
    let center_y = |slot: usize| actual.origins[slot].unwrap().y + actual.sizes[slot][1] / 2.0;
    assert!(center_y(1) < center_y(2));
    assert!(center_y(2) < center_y(3));
}

#[test]
fn container_turn_counts_semantic_arrows_on_reversed_boundary_edges() {
    let actual = match_named_case(named_case("reversed-semantic-boundary-arrows"));
    assert!(actual.turned);
    assert!(actual.origins[2].unwrap().y > actual.origins[1].unwrap().y);
}

#[test]
fn container_turn_does_not_create_transverse_flow_from_opposing_incidence() {
    let actual = match_named_case(named_case("opposing-vertical-incidence"));
    assert!(actual.failure.is_none());
    assert_eq!(actual.restored_storage, Some(true));
}

#[test]
fn container_turn_counts_parallel_internal_incidence_only_once() {
    let actual = match_named_case(named_case("parallel-incidence-counts-once"));
    assert!(actual.failure.is_none());
    assert_eq!(actual.restored_storage, Some(true));
}

#[test]
fn container_turn_checks_a_sibling_loop_during_whole_attempt_preflight() {
    let with_loop = match_named_case(named_case("sibling-loop"));
    assert_eq!(with_loop.restored_storage, Some(true));
    let without_loop = match_named_case(named_case("without-sibling-loop"));
    assert!(without_loop.turned);
    assert!(without_loop.origins[2].unwrap().y > without_loop.origins[1].unwrap().y);
}

#[test]
fn canceled_orientation_preflight_and_turn_preserve_geometry() {
    let name = "canceled-orientation-preflight";
    let result = match_named_case(named_case(name));
    assert!(matches!(result.failure, Some(Failure::Cancelled)));
    assert_eq!(result.restored_storage, Some(true));

    let case = named_case(name);
    let mut arena = source_fixture(&case.input.graph).unwrap();
    let before = geometry_slots(&arena);
    let mut work = WorkGuard::new(
        Cancellation::None,
        "PlacementTransactions",
        case.input.limit,
    )
    .unwrap();
    let scope = InteriorScope {
        view: arena.root(),
        root: case.input.root,
        has_ancestor_obstacles: false,
        orientation: OrientationContext { disabled: false },
    };
    let cancel = || Some(CancelReason::Cancelled);
    assert_eq!(
        orient_source_interior(
            &mut arena,
            scope,
            None,
            Cancellation::Poll(&cancel),
            &mut work,
            None
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(work.used(), 0);
    assert!(geometry_slots(&arena) == before);
}

#[test]
fn container_orientation_preflight_sees_loops_on_hidden_cluster_members() {
    let case = named_case("hidden-member-loop");
    let arena = source_fixture(&case.input.graph).unwrap();
    assert!(case.input.local_edges.iter().any(|&slot| {
        let edge = &arena.ordered_graph.edges[slot];
        edge.from == edge.to && !arena.view(arena.root()).nodes.contains(&edge.from)
    }));
    let actual = match_named_case(case);
    assert!(actual.failure.is_none());
    assert_eq!(actual.maximum_cluster_width, Some(0.0));
    assert_eq!(actual.restored_storage, Some(true));
    assert_eq!(actual.clusters[0].0, Some(Arrangement::Column));
}

#[test]
fn container_orientation_area_budget_restores_the_rejected_cluster() {
    let actual = match_named_case(named_case("arrangement-and-area-budget-1000"));
    assert!(actual.failure.is_none());
    assert!(!actual.turned);
    assert_eq!(actual.maximum_cluster_width, Some(2020.0));
    assert_eq!(actual.restored_storage, Some(true));
    assert_eq!(actual.cell, 100.0);
    assert_eq!(
        actual.clusters,
        [(Some(Arrangement::Column), Some(Arrangement::Column), 20.0)]
    );
    let [before, after] = actual.footprint.unwrap();
    assert_eq!(after, before);
}

#[test]
fn container_orientation_area_budget_accepts_the_smaller_cluster() {
    let case = named_case("arrangement-and-area-budget-500");
    let original = source_fixture(&case.input.graph).unwrap();
    let root = case.input.root.unwrap();
    let body = &original.ordered_graph.nodes[root];
    let members = case.input.clusters[0].members.clone();
    let actual = match_named_case(case);
    assert!(actual.failure.is_none());
    assert!(actual.turned);
    assert_eq!(actual.cell, 100.0);
    assert_eq!(actual.sizes[root], [body.width, body.height]);
    assert_eq!(
        actual.clusters,
        [(Some(Arrangement::Row), Some(Arrangement::Row), 20.0)]
    );
    let [[before_width, before_height], [after_width, after_height]] = actual.footprint.unwrap();
    let before_area = before_width * before_height;
    let after_area = after_width * after_height;
    assert!(after_area > before_area && after_area <= 2.0 * before_area);
    for member in members {
        assert_eq!(actual.sizes[member], [500.0, 40.0]);
    }
}
