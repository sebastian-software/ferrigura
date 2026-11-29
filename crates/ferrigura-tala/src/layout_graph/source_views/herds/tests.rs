// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/herding_test.go.

use std::cell::Cell;

use super::super::tests::arena;
use super::super::{ClusterId, ClusterView};
use super::*;
use crate::Point;
use crate::limits::CancelReason;

fn children(arena: &mut GraphArena, parent: usize, children: &[usize]) {
    for &node in children {
        arena.ordered_graph.nodes[node].parent = Some(parent);
    }
    arena.node_state[parent].is_container = true;
    arena
        .containers_mut(arena.root())
        .insert(Some(parent), children.to_vec());
}

fn abduction(member: usize, cousin: usize, uncle: usize) -> SourceEdgeAbduction {
    SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge: usize::MAX,
        original_from: Some(member),
        original_to: Some(cousin),
        current_from: None,
        current_to: Some(uncle),
    }
}

fn group(arena: &GraphArena, abductions: &[SourceEdgeAbduction]) -> HashMap<usize, Group> {
    arena
        .group_sheep(
            arena.root(),
            Some(0),
            abductions.iter().map(Some),
            Cancellation::None,
        )
        .unwrap()
}

fn assign(
    arena: &mut GraphArena,
    abductions: &[SourceEdgeAbduction],
) -> Result<(), AssignHerdsError> {
    arena.assign_herds(arena.root(), Some(0), abductions, Cancellation::None)
}

fn side(arena: &GraphArena, node: usize) -> Option<HerdSide> {
    arena
        .herd_assignment(node)
        .and_then(|assignment| assignment.orientation.side())
}

fn set_side(arena: &mut GraphArena, node: usize, side: HerdSide) {
    arena.replace_herd_assignment(
        node,
        HerdAssignment {
            orientation: HerdOrientation::Side(side),
            ..HerdAssignment::default()
        },
    );
}

#[test]
fn group_sheep_preserves_children_and_cousin_order() {
    let mut graph = arena(13, &[]);
    children(&mut graph, 0, &[1, 2, 3, 4, 5]);
    for (uncle, cousin) in [(7, 6), (9, 8), (11, 10)] {
        children(&mut graph, uncle, &[cousin]);
    }
    graph.view_mut(graph.root()).nodes.truncate(6);
    for state in &mut graph.node_state[6..] {
        state.graph = None;
    }
    let abductions = [
        abduction(1, 6, 7),
        abduction(2, 6, 7),
        abduction(2, 8, 9),
        abduction(3, 10, 11),
        abduction(4, 10, 11),
        abduction(5, 12, 12),
    ];
    let groups = group(&graph, &abductions);
    assert_eq!(groups[&7].members, [1, 2]);
    assert_eq!(groups[&9].members, [2]);
    assert_eq!(groups[&11].members, [3, 4]);
    assert!(!groups.contains_key(&12));
    assert_eq!(
        groups[&7].cousins,
        HashMap::from([(1, vec![6]), (2, vec![6])])
    );
}

#[test]
fn group_sheep_uses_the_direct_child_for_nested_members() {
    let mut graph = arena(5, &[]);
    for (parent, child) in [(0, 1), (1, 2), (4, 3)] {
        children(&mut graph, parent, &[child]);
    }
    let groups = group(&graph, &[abduction(2, 3, 4)]);
    assert_eq!(groups[&4].members, [1]);
    assert_eq!(groups[&4].cousins[&1], [3]);
}

#[test]
fn group_sheep_uses_the_vessel_for_a_cluster_member() {
    let mut graph = arena(7, &[]);
    children(&mut graph, 0, &[1, 4]);
    children(&mut graph, 6, &[5]);
    graph.cluster_records.push(ClusterView {
        vessel: Some(4),
        nodes: vec![2, 3].into(),
        ..ClusterView::default()
    });
    graph.node_state[2].cluster = Some(ClusterId(0));
    graph.node_state[3].cluster = Some(ClusterId(0));

    let groups = group(&graph, &[abduction(2, 5, 6), abduction(1, 5, 6)]);
    assert_eq!(groups[&6].members, [1, 4]);
    assert_eq!(
        groups[&6].cousins,
        HashMap::from([(1, vec![5]), (4, vec![5])])
    );
}

#[test]
fn assign_herds_propagates_the_placed_cousins_choice_to_overlapping_groups() {
    let mut graph = arena(10, &[]);
    children(&mut graph, 0, &[1, 2, 3, 4, 5]);
    children(&mut graph, 7, &[6]);
    children(&mut graph, 9, &[8]);
    graph.node_state[8].top_left = None;
    set_side(&mut graph, 6, HerdSide::Right);
    let abductions = [
        abduction(1, 6, 7),
        abduction(2, 6, 7),
        abduction(1, 8, 9),
        abduction(2, 8, 9),
        abduction(3, 8, 9),
        abduction(4, 8, 9),
        abduction(5, 8, 9),
    ];
    assign(&mut graph, &abductions).unwrap();
    for node in 1..=5 {
        assert_eq!(side(&graph, node), Some(HerdSide::Left));
    }
    assert_eq!(
        graph.herd_assignment(6).unwrap().opposite_side_paired,
        HashSet::from([7])
    );
}

#[test]
fn assign_herds_uses_both_sides_and_counts_the_uncle_once() {
    let mut graph = arena(6, &[]);
    children(&mut graph, 0, &[1, 2]);
    children(&mut graph, 4, &[3]);
    graph.ordered_graph.nodes[4].height = 30.0;
    assert!(HerdSide::Right.can_use_both([10.0, 30.0]));
    set_side(&mut graph, 3, HerdSide::Right);
    graph.herd_records[0].opposite_side_paired.insert(5);
    let abductions = [abduction(1, 3, 4), abduction(2, 3, 4)];
    assign(&mut graph, &abductions).unwrap();
    assert_eq!(graph.herd_assignment(3).unwrap().same_side_paired.len(), 1);

    set_side(&mut graph, 3, HerdSide::Right);
    assign(&mut graph, &abductions).unwrap();
    let cousin = graph.herd_assignment(3).unwrap();
    assert_eq!(cousin.opposite_side_paired.len(), 1);
    assert_eq!(cousin.same_side_paired.len(), 0);
}

#[test]
fn assign_herds_connects_unplaced_groups_with_common_members_in_both_uncle_orders() {
    let mut graph = arena(15, &[]);
    children(&mut graph, 0, &[1, 2, 3, 4, 5, 6]);
    for (uncle, cousin) in [(7, 8), (9, 10), (11, 12), (13, 14)] {
        children(&mut graph, uncle, &[cousin]);
        graph.node_state[cousin].top_left = None;
    }
    let abductions: Vec<_> = (1..=6)
        .map(|node| {
            let uncle = 7 + ((node - 1) / 2) * 2;
            abduction(node, uncle + 1, uncle)
        })
        .chain((1..=6).map(|node| abduction(node, 14, 13)))
        .collect();

    for descending in [false, true] {
        if descending {
            for (uncle, id) in [(7, -2), (9, -3), (13, -1)] {
                graph.ordered_graph.nodes[uncle].id = id;
            }
        } else {
            for uncle in [7, 9, 11, 13] {
                graph.ordered_graph.nodes[uncle].id = 6;
            }
        }
        for state in &mut graph.node_state[1..=6] {
            state.herd = None;
        }
        assign(&mut graph, &abductions).unwrap();
        for node in 1..=6 {
            assert_eq!(side(&graph, node), Some(HerdSide::Top));
        }
    }
}

#[test]
fn apply_herd_virally_rejects_conflicting_orientations() {
    let mut graph = arena(3, &[]);
    set_side(&mut graph, 1, HerdSide::Left);
    set_side(&mut graph, 2, HerdSide::Right);
    let groups = HashMap::from([(
        0,
        Group {
            members: vec![1, 2],
            ..Group::default()
        },
    )]);
    assert_eq!(
        graph.apply_herd_virally(&[0], &groups, Cancellation::None),
        Err(AssignHerdsError::InconsistentSide(
            2,
            HerdOrientation::Side(HerdSide::Right),
            HerdOrientation::Side(HerdSide::Left)
        ))
    );
}

#[test]
fn assign_herds_rejects_an_uncle_missing_its_container_children() {
    let mut graph = arena(6, &[]);
    children(&mut graph, 0, &[1, 2]);
    graph.node_state[3].is_container = true;
    graph.ordered_graph.nodes[4].parent = Some(3);
    graph.ordered_graph.nodes[5].parent = Some(3);
    let abductions = [abduction(1, 4, 3), abduction(2, 5, 3)];
    assert_eq!(
        assign(&mut graph, &abductions),
        Err(AssignHerdsError::MissingUncleChildren(3))
    );
}

#[test]
fn assign_herds_reconciles_overlapping_group_constraints_and_counts() {
    for (first_wide, last_wide, last, want) in [
        (true, true, HerdSide::Bottom, Some(HerdSide::Top)),
        (true, false, HerdSide::Bottom, Some(HerdSide::Top)),
        (true, false, HerdSide::Top, Some(HerdSide::Bottom)),
        (false, false, HerdSide::Bottom, None),
    ] {
        let mut graph = arena(9, &[]);
        children(&mut graph, 0, &[1, 2, 3]);
        children(&mut graph, 4, &[6]);
        children(&mut graph, 5, &[7]);
        for (uncle, wide) in [(4, first_wide), (5, last_wide)] {
            graph.ordered_graph.nodes[uncle].width = if wide { 300.0 } else { 100.0 };
            graph.ordered_graph.nodes[uncle].height = 100.0;
        }
        for (node, side) in [(6, HerdSide::Top), (7, last)] {
            graph.node_state[node].top_left = Some(Point { x: 0.0, y: 0.0 });
            set_side(&mut graph, node, side);
            let assignment = graph.node_state[node].herd.unwrap();
            graph.herd_records[assignment.0]
                .opposite_side_paired
                .insert(8);
        }
        let abductions = [
            abduction(1, 6, 4),
            abduction(2, 6, 4),
            abduction(2, 7, 5),
            abduction(3, 7, 5),
        ];
        assign(&mut graph, &abductions).unwrap();
        for node in 1..=3 {
            assert_eq!(side(&graph, node), want);
        }
        assert_eq!(
            graph.herd_assignment(6).unwrap().same_side_paired.len(),
            usize::from(want == Some(HerdSide::Top))
        );
        assert_eq!(
            graph.herd_assignment(7).unwrap().same_side_paired.len(),
            usize::from(want == Some(last))
        );
    }
}

fn clustered_herd() -> (GraphArena, [SourceEdgeAbduction; 2]) {
    let mut graph = arena(6, &[]);
    children(&mut graph, 0, &[1, 2]);
    children(&mut graph, 4, &[3]);
    graph.node_state[3].top_left = None;
    let entities = graph.view(graph.root()).entities;
    graph.cluster_records.push(ClusterView {
        vessel: Some(1),
        nodes: vec![5].into(),
        arrangement: Some(Arrangement::Column),
        ..ClusterView::default()
    });
    graph
        .tables
        .clusters
        .get_mut(entities.clusters)
        .insert(1, ClusterId(0));
    graph.node_state[1].is_cluster_vessel = true;
    (graph, [abduction(1, 3, 4), abduction(2, 3, 4)])
}

#[test]
fn assign_herds_matches_source_publication_and_orientation_at_every_poll() {
    for at in 0..=12 {
        let (mut graph, abductions) = clustered_herd();
        let checks = Cell::new(0);
        let cancellation = || {
            checks.set(checks.get() + 1);
            (checks.get() == at).then_some(CancelReason::Cancelled)
        };
        let result = graph.assign_herds(
            graph.root(),
            Some(0),
            &abductions,
            Cancellation::Poll(&cancellation),
        );
        let cancels = (1..=11).contains(&at);
        if cancels {
            assert_eq!(
                result,
                Err(AssignHerdsError::Cancelled(WorkError {
                    location: "AssignHerds",
                    kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
                }))
            );
        } else {
            assert_eq!(result, Ok(()));
        }
        assert_eq!(checks.get(), if cancels { at } else { 11 });
        let published = !cancels || at >= 10;
        let expected = published.then_some(HerdSide::Top);
        assert_eq!(side(&graph, 1), expected);
        assert_eq!(side(&graph, 2), expected);
        if published {
            assert_ne!(graph.node_state[1].herd, graph.node_state[2].herd);
        } else {
            assert!(graph.herd_records.is_empty());
        }
        assert_eq!(
            graph.cluster_records[0].arrangement,
            Some(if cancels {
                Arrangement::Column
            } else {
                Arrangement::Row
            })
        );
    }
}

#[test]
fn assign_herds_matches_source_same_side_ownership_for_placed_cousins() {
    let (mut graph, abductions) = clustered_herd();
    graph.node_state[3].top_left = Some(Point { x: 1.0, y: 2.0 });
    graph.ordered_graph.nodes[4].height = 20.0;
    set_side(&mut graph, 3, HerdSide::Right);
    graph.herd_records[0].opposite_side_paired.insert(5);
    assign(&mut graph, &abductions).unwrap();
    for node in 1..=3 {
        let assignment = graph.herd_assignment(node).unwrap();
        assert_eq!(
            assignment.orientation,
            HerdOrientation::Side(HerdSide::Right)
        );
        assert_eq!(assignment.same_side_paired, HashSet::from([4]));
        assert_eq!(
            assignment.opposite_side_paired.len(),
            usize::from(node == 3)
        );
    }
}

#[test]
fn apply_herds_virally_copies_the_source_default_orientation_and_pairs() {
    let mut graph = arena(4, &[]);
    graph.replace_herd_assignment(
        1,
        HerdAssignment {
            value: 7.0,
            same_side_paired: HashSet::from([3]),
            ..HerdAssignment::default()
        },
    );
    let groups = HashMap::from([(
        0,
        Group {
            members: vec![1, 2],
            ..Group::default()
        },
    )]);
    graph
        .apply_herd_virally(&[0], &groups, Cancellation::None)
        .unwrap();
    assert_ne!(graph.node_state[1].herd, graph.node_state[2].herd);
    let copy = graph.herd_assignment(2).unwrap();
    assert_eq!(copy.orientation, HerdOrientation::TopLeft);
    assert_eq!(copy.value, 7.0);
    assert_eq!(copy.same_side_paired, HashSet::from([3]));
}

#[test]
fn herd_fences_sync_to_the_matching_graph_bound() {
    // Original pinned proximity_test.go source writes each fence from the
    // matching side of the graph bounds, rather than the node's own far edge.
    let mut graph = arena(2, &[]);
    graph.node_state[0].top_left = Some(Point { x: 20.0, y: 30.0 });
    graph.node_state[1].top_left = Some(Point { x: 100.0, y: 80.0 });
    set_side(&mut graph, 0, HerdSide::Top);
    set_side(&mut graph, 1, HerdSide::Right);

    let view = graph.root();
    assert_eq!(
        graph.source_graph_bounds(view, true),
        Ok([Point { x: 20.0, y: 30.0 }, Point { x: 110.0, y: 90.0 }])
    );
    graph.sync_source_herd_fences(view).unwrap();
    assert_eq!(graph.herd_assignment(0).unwrap().value, 30.0);
    assert_eq!(graph.herd_assignment(1).unwrap().value, 110.0);
}
