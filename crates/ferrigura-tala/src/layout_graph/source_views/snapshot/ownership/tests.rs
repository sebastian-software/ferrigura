// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/layoutgraph/node_graph_ownership_test.go.

use std::{cell::Cell, sync::Arc};

use super::super::super::{
    ClusterId, ClusterView, Direction, HerdAssignment, HerdId, HierarchyId, HierarchyView,
    LongDistanceNeighborRequirements, SequenceId, SequenceView, SourceEdgeAbduction, TreeId,
    TreeView, tests::arena,
};
use super::*;
use crate::limits::{CancelReason, WorkErrorKind};

fn runtime_ownership_fixture() -> GraphArena {
    let mut arena = arena(32, &[[0, 1], [15, 16], [18, 19]]);
    let root = arena.root();
    arena.view_mut(root).nodes = vec![0];
    arena.view_mut(root).edges = vec![0];
    for slot in 0..31 {
        arena.node_state[slot].graph = Some(arena.new_view());
    }
    for node in &mut arena.ordered_graph.nodes[2..] {
        node.incident_edges.clear();
    }
    arena.containers_mut(root).clear();
    arena.containers_mut(root).insert(Some(2), vec![3]);
    arena.ordered_graph.nodes[0].parent = Some(4);
    arena.node_state[0].nears.insert(5);
    arena.node_state[0].long_distance_neighbors.insert(
        6,
        LongDistanceNeighborRequirements {
            edge_count: 1,
            ..LongDistanceNeighborRequirements::default()
        },
    );

    arena.cluster_records.push(ClusterView {
        vessel: Some(7),
        nodes: vec![8].into(),
        container: Some(9),
        abductions: vec![SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 1,
            original_from: Some(13),
            original_to: Some(14),
            current_from: Some(15),
            current_to: Some(16),
        }]
        .into(),
        ..ClusterView::default()
    });
    arena.node_state[0].cluster = Some(ClusterId(0));
    arena.node_state[8].cluster = Some(ClusterId(0));
    arena.clusters_mut(root).insert(7, ClusterId(0));

    arena.sequence_records.push(SequenceView {
        vessel: Some(10),
        nodes: vec![11].into(),
        container: Some(12),
        ..SequenceView::default()
    });
    arena.node_state[0].sequence = Some(SequenceId(0));
    arena.node_state[11].sequence = Some(SequenceId(0));
    arena.sequences_mut(root).insert(10, SequenceId(0));

    arena.tree_records = vec![
        TreeView {
            node: 18,
            parent: Some(TreeId(1)),
            children: vec![TreeId(2)].into(),
            sentinel_edge: Some(2),
            orientation: None,
        },
        TreeView {
            node: 20,
            parent: None,
            children: Default::default(),
            sentinel_edge: None,
            orientation: None,
        },
        TreeView {
            node: 21,
            parent: None,
            children: Default::default(),
            sentinel_edge: None,
            orientation: None,
        },
    ];
    let entities = arena.view(root).entities;
    arena
        .tables
        .trees
        .get_mut(entities.trees)
        .insert(Some(17), vec![TreeId(0)].into());
    let node_to_tree = arena
        .tables
        .node_to_tree
        .insert([(22, TreeId(0))].into_iter().collect());
    arena.view_mut(root).entities.node_to_tree = Some(node_to_tree);
    arena
        .tables
        .hubs
        .get_mut(entities.hubs)
        .insert(23, vec![24].into());
    let siblings = arena
        .tables
        .common_uncle_siblings
        .insert([(25, Arc::new(vec![26].into()))].into_iter().collect());
    arena.view_mut(root).entities.common_uncle_siblings = Some(siblings);
    arena.directions_mut(root).insert(Some(27), Direction::Top);

    arena.herd_records.push(HerdAssignment {
        opposite_side_paired: [28].into(),
        same_side_paired: [29].into(),
        ..HerdAssignment::default()
    });
    arena.node_state[0].herd = Some(HerdId(0));
    arena.hierarchy_records.push(HierarchyView {
        levels: [(30, 1)].into_iter().collect(),
        level_count: 2,
    });
    arena.node_state[0].hierarchy = Some(HierarchyId(0));
    arena
}

#[test]
fn captures_exact_owner_for_every_runtime_topology_reference() {
    let mut arena = runtime_ownership_fixture();
    let snapshot = arena
        .snapshot_node_graph_ownership(arena.root(), Cancellation::None)
        .unwrap();
    assert_eq!(snapshot.0.len(), 31);
    let owners: Vec<_> = arena.node_state.iter().map(|state| state.graph).collect();
    let temporary = arena.new_view();
    for node in &mut arena.node_state {
        node.graph = Some(temporary);
    }
    snapshot.restore(&mut arena);
    for (index, owner) in owners.into_iter().take(31).enumerate() {
        assert_eq!(arena.node_state[index].graph, owner);
    }
    assert_eq!(arena.node_state[31].graph, Some(temporary));
}

#[test]
fn cancellation_during_owner_capture_leaves_every_owner_in_place() {
    let arena = runtime_ownership_fixture();
    let owners: Vec<_> = arena.node_state.iter().map(|state| state.graph).collect();
    let checks = Cell::new(0);
    let cancel = || {
        let next = checks.get() + 1;
        checks.set(next);
        (next >= 4).then_some(CancelReason::Cancelled)
    };
    let result = arena.snapshot_node_graph_ownership(arena.root(), Cancellation::Poll(&cancel));
    assert!(matches!(
        result,
        Err(SnapshotError::Work(error)) if error.kind == WorkErrorKind::Cancelled(CancelReason::Cancelled)
    ));
    assert_eq!(
        arena
            .node_state
            .iter()
            .map(|state| state.graph)
            .collect::<Vec<_>>(),
        owners
    );
}
