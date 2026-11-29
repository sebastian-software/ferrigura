// SPDX-License-Identifier: MPL-2.0

use super::{HierarchyCandidatesInput, hierarchy_candidates_checkpoint};

#[derive(serde::Deserialize)]
struct EligibilityCase {
    name: String,
    input: HierarchyCandidatesInput,
    expected: serde_json::Value,
}

#[test]
fn source_eligibility_and_isolated_membership_match_go() {
    let cases: Vec<EligibilityCase> =
        serde_json::from_str(include_str!("testdata/eligibility.json")).unwrap();
    for case in cases {
        let capture = hierarchy_candidates_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(capture).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

use super::{HierarchyBuildInput, hierarchy_build_checkpoint};

#[derive(serde::Deserialize)]
struct BuildCase {
    name: String,
    input: HierarchyBuildInput,
    expected: serde_json::Value,
}

fn pinned_builds() -> Vec<BuildCase> {
    serde_json::from_str(include_str!("testdata/discovery.json")).unwrap()
}

fn check_build(case: BuildCase) {
    let result = hierarchy_build_checkpoint(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        case.expected,
        "{}",
        case.name
    );
}

#[test]
fn build_flow_rules_match_source_decisions_and_levels() {
    for case in pinned_builds().into_iter().take(19) {
        check_build(case);
    }
}

#[test]
fn build_hierarchy_matches_source_levels() {
    check_build(
        pinned_builds()
            .into_iter()
            .find(|case| case.name == "classic_ranked_branch")
            .unwrap(),
    );
}

#[test]
fn automatic_split_join_uses_only_its_local_direction() {
    for case in pinned_builds().into_iter().skip(21) {
        check_build(case);
    }
}

#[test]
fn build_flow_rules_propagate_preexisting_cancellation() {
    use crate::limits::{CancelReason, Cancellation};

    let case = pinned_builds()
        .into_iter()
        .find(|case| case.name == "fanin")
        .unwrap();
    let result = super::proof::build_with_cancellation(
        case.input,
        Cancellation::Poll(&|| Some(CancelReason::Cancelled)),
    );
    assert_eq!(result.unwrap_err(), crate::Error::Cancelled);
}

#[test]
fn build_workflow_respects_source_minimum_extent() {
    use serde_json::json;

    for (direction, width, height, force, accepted) in [
        ("Bottom", 80, 300, false, false),
        ("Right", 300, 80, false, false),
        ("Bottom", 300, 80, false, true),
        ("Right", 80, 300, false, true),
        ("Bottom", 80, 300, true, true),
    ] {
        let nodes: Vec<_> = (0..81).map(|id| json!({
            "id": id, "width": width, "height": height, "fixed": false, "table": false,
            "isContainer": false, "forceHierarchy": false, "nears": [], "active": true, "ownsGraph": true,
        })).collect();
        let edges: Vec<_> = [(0, 1), (0, 2), (1, 3), (2, 3)]
            .into_iter()
            .chain((3..80).map(|id| (id, id + 1)))
            .enumerate()
            .map(|(index, (from, to))| {
                json!({
                    "id": 100 + index, "from": from, "to": to, "arrows": ["none", "triangle"],
                })
            })
            .collect();
        let input = serde_json::from_value(json!({
            "scope": {
                "graph": {"nodes": nodes, "edges": edges, "containers": [], "sequences": [],
                    "rootHierarchy": false, "extractOnly": false},
                "directions": [[null, direction]],
            },
            "force": force,
        }))
        .unwrap();
        let capture = hierarchy_build_checkpoint(input).unwrap();
        let expected = if accepted {
            let levels: Vec<_> = (0_i64..81)
                .map(|id| [id, if id == 1 { 1 } else { (id - 1).max(0) }])
                .collect();
            json!({"levels": levels, "levelCount": 80, "usedDirectedSplitJoin": false})
        } else {
            json!({"levels": null, "levelCount": null, "usedDirectedSplitJoin": false})
        };
        assert_eq!(
            serde_json::to_value(capture).unwrap(),
            expected,
            "{direction} {width}x{height} force={force}"
        );
    }
}

#[test]
fn forced_feedback_ranks_use_source_parallel_weights_and_neutral_order() {
    check_build(
        pinned_builds()
            .into_iter()
            .find(|case| case.name == "forced_weighted_cycle")
            .unwrap(),
    );
}

#[derive(serde::Deserialize)]
struct AssignmentCase {
    name: String,
    input: super::HierarchyAssignInput,
    expected: serde_json::Value,
}

fn check_assignment(name: &str) {
    let cases: Vec<AssignmentCase> =
        serde_json::from_str(include_str!("testdata/assignment.json")).unwrap();
    let case = cases.into_iter().find(|case| case.name == name).unwrap();
    let capture = super::hierarchy_assign_checkpoint(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(capture).unwrap(),
        case.expected,
        "{name}"
    );
}

#[test]
fn recomputation_clears_membership_of_detached_trees() {
    check_assignment("detached-trees");
}

#[test]
fn disconnected_components_have_distinct_hierarchy_identity() {
    check_assignment("distinct-disconnected");
}

#[test]
fn external_near_retains_its_ownership_and_membership() {
    check_assignment("external-near-retains-membership");
}

#[test]
fn assignment_recomputes_derived_membership_and_reverse_map() {
    check_assignment("stale-reverse");
    check_assignment("now-undirected");
}

#[test]
fn external_edge_restores_original_graph_owner() {
    check_assignment("external-edge-restores-owner");
}

#[test]
fn fixed_descendant_disqualifies_its_container_even_when_forced() {
    check_assignment("fixed-descendant-veto");
}

#[test]
fn assignment_inherits_levels_and_restores_container_abductions() {
    check_assignment("eligible-container-inherits-ranks-and-restores-abductions");
    check_assignment("recursive-ineligible-container-restores-edges");
}

#[derive(serde::Deserialize)]
struct PlacementCase {
    name: String,
    input: super::PlacementGraphInput,
    expected: serde_json::Value,
}

fn check_placement_graph(name: &str) {
    let cases: Vec<PlacementCase> =
        serde_json::from_str(include_str!("testdata/placement-graph.json")).unwrap();
    let case = cases.into_iter().find(|case| case.name == name).unwrap();
    let capture = super::placement_graph_checkpoint(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(capture).unwrap(),
        case.expected,
        "{name}"
    );
}

#[test]
fn builds_source_placement_nodes() {
    check_placement_graph("simple-placement-nodes");
}

#[test]
fn builds_nested_placement_children() {
    check_placement_graph("nested-container-inventory");
}

#[test]
fn creates_ordered_table_column_dummies() {
    check_placement_graph("table-inventory");
}

#[test]
fn breaks_long_connections_with_level_dummies() {
    check_placement_graph("break-long-connection");
}

#[test]
fn connects_levels_independent_of_declared_endpoints() {
    check_placement_graph("connect-levels-reversed-endpoints");
}

#[test]
fn connects_only_the_authored_container_descendant() {
    check_placement_graph("nested-connection");
}

#[test]
fn connects_both_table_bodies_and_column_endpoints() {
    check_placement_graph("table-column-connections");
}

#[test]
fn assigns_level_ranks_in_container_dfs_order() {
    check_placement_graph("depth-first-ranks");
}

#[test]
fn removes_table_column_nodes_after_ordering() {
    check_placement_graph("remove-table-dummies");
}

#[test]
fn drops_only_long_chains_for_table_column_links() {
    check_placement_graph("table-column-chain");
    check_placement_graph("remove-table-column-chain");
}

#[test]
fn nested_hierarchy_shuffle_preserves_the_independent_source_random_stream() {
    for name in ["nested-shuffle-0", "nested-shuffle-1", "nested-shuffle-3"] {
        check_placement_graph(name);
    }
}

#[test]
fn crossing_and_sifting_order_match_pinned_go() {
    let cases: Vec<PlacementCase> =
        serde_json::from_str(include_str!("testdata/crossing-order.json")).unwrap();
    for case in cases {
        let capture = super::placement_graph_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(capture).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn global_sifting_retains_the_shorter_order_at_equal_crossings() {
    let cases: Vec<PlacementCase> =
        serde_json::from_str(include_str!("testdata/crossing-order.json")).unwrap();
    let mut cases: std::collections::HashMap<_, _> = cases
        .into_iter()
        .map(|case| (case.name, (case.input, case.expected)))
        .collect();
    let mut score = |name: &str| {
        let (input, expected) = cases.remove(name).unwrap();
        let actual =
            serde_json::to_value(super::placement_graph_checkpoint(input).unwrap()).unwrap();
        assert_eq!(actual["score"], expected["score"]);
        (
            actual["score"][0].as_i64().unwrap(),
            actual["score"][1].as_f64().unwrap(),
        )
    };
    let before = score("sifting-equal-crossings");
    let after = score("sifting-equal-sifted");
    assert_eq!(before.0, 2);
    assert_eq!(after.0, before.0);
    assert!(after.1 <= before.1 + 0.0001);
}

#[test]
fn source_rank_geometry_before_alignment_matches_go() {
    let cases: Vec<PlacementCase> =
        serde_json::from_str(include_str!("testdata/rank-rows.json")).unwrap();
    for case in cases {
        let capture = super::placement_graph_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(capture).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn source_hierarchy_alignment_and_wrapped_frames_match_go() {
    let cases: Vec<PlacementCase> =
        serde_json::from_str(include_str!("testdata/aligned.json")).unwrap();
    for case in cases {
        let capture = super::placement_graph_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(capture).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn source_hierarchy_inner_transactions_match_go_geometry_work_and_rng() {
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        input: super::PlacementInnerInput,
        expected: serde_json::Value,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!("testdata/inner.json")).unwrap();
    for case in cases {
        let captured = super::placement_inner_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(captured).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

pub(super) fn authored_hierarchy_fixture(
    bodies: &[(i64, f64, f64)],
    links: &[[i64; 2]],
    hierarchy: &[(i64, usize)],
) -> crate::layout_graph::source_views::GraphArena {
    use serde_json::{Value, json};

    let nodes: Vec<Value> = bodies
        .iter()
        .map(|&(id, width, height)| {
            json!({
                "id": id, "width": width, "height": height, "fixed": false,
                "active": true, "ownsGraph": true, "nears": [], "table": false,
                "forceHierarchy": false, "isContainer": false
            })
        })
        .collect();
    let roots: Vec<_> = bodies.iter().map(|body| body.0).collect();
    let edges: Vec<_> = links
        .iter()
        .enumerate()
        .map(|(i, &[from, to])| {
            json!({
                "id": 100 + i, "from": from, "to": to, "arrows": ["", "triangle"]
            })
        })
        .collect();
    super::proof::fixture(
        serde_json::from_value(json!({
            "graph": {
                "nodes": nodes, "edges": edges, "containers": [[null, roots]],
                "sequences": [], "rootHierarchy": false, "extractOnly": false
            },
            "memberships": if hierarchy.is_empty() { Vec::new() } else { vec![hierarchy] }
        }))
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn places_source_levels_with_aligned_centers_and_spacing() {
    use super::{Discovery, PlacementOptions, candidates, place_nodes_in_hierarchy};
    use crate::go_rand::GoRand;
    use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};

    let mut arena = authored_hierarchy_fixture(
        &[
            (1, 89.0, 100.0),
            (2, 43.0, 87.0),
            (3, 91.0, 67.0),
            (4, 101.0, 101.0),
            (5, 54.0, 43.0),
        ],
        &[[1, 2], [2, 3], [1, 4], [2, 5]],
        &[],
    );
    let view = arena.root();
    arena.compute_cell_size(view);
    let candidates = candidates(&arena, view);
    Discovery::default()
        .assign(&mut arena, view, None, &candidates, Cancellation::None)
        .unwrap();
    let hierarchy = arena.node_state[0].hierarchy.unwrap();
    let levels = &arena.hierarchy_records[hierarchy.0].levels;
    assert_eq!(
        levels
            .iter()
            .map(|(&node, &level)| (node, level))
            .collect::<std::collections::BTreeMap<_, _>>(),
        [(0, 0), (1, 1), (2, 2), (3, 1), (4, 2)].into()
    );
    let mut random = GoRand::new(0);
    let mut work = WorkGuard::new(
        Cancellation::None,
        "PlaceHierarchiesTransactions",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    place_nodes_in_hierarchy(
        &mut arena,
        view,
        &mut random,
        Cancellation::None,
        &mut work,
        PlacementOptions::default(),
    )
    .unwrap();

    const PARENT_SPACING: f64 = 300.0;
    let y = |node: usize| arena.node_state[node].top_left.unwrap().y;
    let height = |node: usize| arena.ordered_graph.nodes[node].height;
    let center = |node| y(node) + height(node) / 2.0;
    let rows = [&[0][..], &[1, 3], &[2, 4]];
    for row in rows {
        for pair in row.windows(2) {
            assert_eq!(center(pair[0]), center(pair[1]));
        }
    }
    for pair in rows.windows(2) {
        let bottom = pair[0]
            .iter()
            .map(|&node| (y(node) + height(node)).round())
            .fold(f64::NEG_INFINITY, f64::max);
        for &node in pair[1] {
            assert!(y(node) - bottom <= PARENT_SPACING);
        }
        assert!(y(pair[1][0]) > y(pair[0][0]));
    }
}

fn own_fixture_children(
    arena: &mut crate::layout_graph::source_views::GraphArena,
    parent: usize,
    children: &[usize],
) {
    let view = arena.root();
    arena.node_state[parent].is_container = true;
    arena.ordered_graph.nodes[parent].children = children.to_vec();
    for &child in children {
        arena.ordered_graph.nodes[child].parent = Some(parent);
    }
    arena
        .ordered_graph
        .roots
        .retain(|slot| !children.contains(slot));
    let containers = arena.containers_mut(view);
    containers
        .get_mut(&None)
        .unwrap()
        .retain(|slot| !children.contains(slot));
    containers.insert(Some(parent), children.to_vec());
}

#[test]
fn placing_hierarchies_preserves_a_fixed_descendant() {
    use super::{PlacementOptions, place_nodes_in_hierarchy, stage};
    use crate::Point;
    use crate::go_rand::GoRand;
    use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};

    let mut arena = authored_hierarchy_fixture(
        &[(1, 200., 160.), (2, 50., 40.), (3, 50., 40.)],
        &[[1, 2]],
        &[(1, 0), (3, 0), (2, 1)],
    );
    let view = arena.root();
    own_fixture_children(&mut arena, 0, &[2]);
    let mut random = GoRand::new(1);
    let before = Point { x: 130., y: 130. };
    arena.node_state[0].top_left = Some(Point { x: 100., y: 100. });
    arena.node_state[1].top_left = Some(Point { x: 500., y: 100. });
    arena.node_state[2].top_left = Some(before);
    arena.ordered_graph.nodes[2].fixed_top_left = Some(before);
    let mut work = WorkGuard::new(
        Cancellation::None,
        "PlaceHierarchiesTransactions",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    stage::place(
        &mut arena,
        view,
        &mut random,
        Cancellation::None,
        Some(&mut work),
        |arena, component, random, context, work| {
            place_nodes_in_hierarchy(
                arena,
                component,
                random,
                context,
                work,
                PlacementOptions::default(),
            )
        },
    )
    .unwrap();
    assert_eq!(arena.node_state[2].top_left, Some(before));
}

#[test]
fn wrapped_hierarchy_containers_preserve_sibling_separation() {
    use super::placement::inner::place_hierarchy_with_random;
    use super::{Discovery, PlacementOptions, candidates, stage};
    use crate::go_rand::GoRand;
    use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};

    let mut arena = authored_hierarchy_fixture(
        &[
            (1, 100., 60.),
            (2, 100., 60.),
            (3, 100., 60.),
            (4, 100., 60.),
            (20, 50., 40.),
            (21, 50., 40.),
        ],
        &[[1, 2], [1, 3], [2, 4], [3, 4], [1, 4]],
        &[],
    );
    let view = arena.root();
    own_fixture_children(&mut arena, 1, &[4]);
    own_fixture_children(&mut arena, 2, &[5]);
    arena.view_mut(view).is_root_hierarchy = true;
    arena.ordered_graph.nodes[1].desired_width = Some(450.);
    arena.ordered_graph.nodes[2].desired_width = Some(450.);
    let candidates = candidates(&arena, view);
    Discovery::default()
        .assign(&mut arena, view, None, &candidates, Cancellation::None)
        .unwrap();
    let mut unused = GoRand::new(1);
    let mut work = WorkGuard::new(
        Cancellation::None,
        "PlaceHierarchiesTransactions",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    stage::place(
        &mut arena,
        view,
        &mut unused,
        Cancellation::None,
        Some(&mut work),
        |arena, component, _, context, work| {
            place_hierarchy_with_random(
                arena,
                component,
                None,
                context,
                work,
                PlacementOptions::default(),
            )
        },
    )
    .unwrap();
    let x = |slot: usize| arena.node_state[slot].top_left.unwrap().x;
    let width = |slot: usize| arena.ordered_graph.nodes[slot].width;
    let mut frames = [[1, 4], [2, 5]];
    frames.sort_by(|[left, _], [right, _]| x(*left).total_cmp(&x(*right)));
    let [[left, _], [right, _]] = frames;
    assert_eq!(width(left), 450.);
    assert_eq!(width(right), 450.);
    assert!(x(right) - x(left) - width(left) >= 60.);
    for [parent, child] in frames {
        assert!(x(child) >= x(parent));
        assert!(x(child) + width(child) <= x(parent) + width(parent));
    }
}
