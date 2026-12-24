// SPDX-License-Identifier: MPL-2.0
// Observer: tools/tala-pilot/trace-source-detach-nears-test.go.txt.

use std::cell::Cell;

use super::super::tests::arena;
use super::super::{ClusterId, ClusterView, HierarchyId, HierarchyView, SequenceId, SequenceView};
use super::*;
use crate::fast_hash::FastHashSet;
use crate::limits::{CancelReason, WorkErrorKind};

fn fixture() -> (GraphArena, ViewId) {
    let mut arena = arena(10, &[]);
    let owner = arena.root();
    let scope = arena.new_view();
    arena.view_mut(scope).nodes = vec![2, 6, 8];
    for (node, parent) in [
        None,
        None,
        Some(0),
        Some(0),
        Some(0),
        Some(1),
        Some(0),
        Some(1),
        Some(0),
        Some(1),
    ]
    .into_iter()
    .enumerate()
    {
        arena.ordered_graph.nodes[node].parent = parent;
    }
    arena
        .hierarchy_records
        .extend([HierarchyView::default(), HierarchyView::default()]);
    for node in [2, 3, 5, 7, 9] {
        arena.node_state[node].hierarchy = Some(HierarchyId(0));
    }
    arena.node_state[4].hierarchy = Some(HierarchyId(1));

    arena.cluster_records.push(ClusterView {
        vessel: Some(6),
        nodes: vec![7].into(),
        ..ClusterView::default()
    });
    arena.node_state[7].cluster = Some(ClusterId(0));
    arena.clusters_mut(owner).insert(6, ClusterId(0));
    arena.sequence_records.push(SequenceView {
        vessel: Some(8),
        nodes: vec![9].into(),
        owner: Some(owner),
        ..SequenceView::default()
    });
    arena.node_state[9].sequence = Some(SequenceId(0));
    arena.sequences_mut(owner).insert(8, SequenceId(0));

    for (node, nears) in [
        (2, &[3, 4, 5, 7][..]),
        (5, &[2][..]),
        (7, &[3, 5][..]),
        (9, &[3, 4][..]),
    ] {
        arena.node_state[node].nears = nears.iter().copied().collect();
    }
    (arena, scope)
}

fn rows(arena: &GraphArena) -> Vec<Vec<usize>> {
    arena
        .node_state
        .iter()
        .enumerate()
        .filter_map(|(node, state)| {
            if state.nears.is_empty() {
                return None;
            }
            let mut row = vec![node];
            row.extend(state.nears.iter().copied());
            row[1..].sort_unstable();
            Some(row)
        })
        .collect()
}

fn original() -> Vec<Vec<usize>> {
    vec![
        vec![2, 3, 4, 5, 7],
        vec![5, 2],
        vec![7, 3, 5],
        vec![9, 3, 4],
    ]
}

fn detached() -> Vec<Vec<usize>> {
    vec![vec![2, 3, 7], vec![5, 2], vec![7, 3], vec![9, 3]]
}

#[test]
fn detach_placement_nears_uses_hierarchy_identity_and_node_owned_groups() {
    let (mut arena, scope) = fixture();
    assert!(arena.clusters(scope).is_empty() && arena.sequences(scope).is_empty());
    let mut restore = arena
        .detach_placement_nears(scope, Cancellation::None)
        .unwrap();
    assert_eq!(rows(&arena), detached());
    restore.restore(&mut arena);
    assert_eq!(rows(&arena), original());
    restore.restore(&mut arena);
    assert_eq!(rows(&arena), original());
}

#[test]
fn detach_placement_nears_cancellation_preserves_original_directions() {
    for stop in 0..=3 {
        let (mut arena, scope) = fixture();
        let polls = Cell::new(0);
        let cancellation = || {
            polls.set(polls.get() + 1);
            (polls.get() == stop).then_some(CancelReason::Cancelled)
        };
        let actual = arena.detach_placement_nears(scope, Cancellation::Poll(&cancellation));
        let cancels = stop == 1 || stop == 2;
        assert_eq!(polls.get(), if cancels { stop } else { 2 });
        match actual {
            Ok(mut restore) => {
                assert!(!cancels);
                assert_eq!(rows(&arena), detached());
                restore.restore(&mut arena);
            }
            Err(error) => {
                assert!(cancels);
                assert_eq!(
                    error,
                    DetachNearsError::Work(WorkError {
                        location: "DetachPlacementNears",
                        kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
                    })
                );
            }
        }
        assert_eq!(rows(&arena), original());
    }
}

#[test]
fn detach_placement_nears_charges_nodes_members_and_directed_references() {
    for limit in 0..=14 {
        let (mut arena, scope) = fixture();
        let mut guard = WorkGuard::new(Cancellation::None, "DetachPlacementNears", limit).unwrap();
        let actual = arena.detach_placement_nears_guarded(scope, &mut guard);
        if limit < 13 {
            assert!(
                matches!(actual, Err(DetachNearsError::Work(WorkError {kind: WorkErrorKind::Limit(exceeded), ..})) if exceeded == limit)
            );
            assert_eq!(guard.used(), limit + 1);
            assert_eq!(rows(&arena), original());
        } else {
            let mut restore = actual.unwrap();
            assert_eq!(guard.used(), 13);
            assert_eq!(rows(&arena), detached());
            arena.node_state[2].nears = FastHashSet::from_iter([6]);
            restore.restore(&mut arena);
            assert_eq!(arena.node_state[2].nears, FastHashSet::from_iter([4, 5, 6]));
            restore.restore(&mut arena);
            assert_eq!(arena.node_state[2].nears, FastHashSet::from_iter([4, 5, 6]));
        }
    }
}

#[test]
fn detach_placement_nears_keeps_the_split_local_and_restores_for_packing() {
    use super::super::SplitOptions;

    let mut graph = arena(4, &[]);
    let root = graph.root();
    graph.hierarchy_records.extend([
        HierarchyView {
            levels: [(0, 0), (1, 1)].into_iter().collect(),
            level_count: 2,
        },
        HierarchyView {
            levels: [(2, 0)].into_iter().collect(),
            level_count: 1,
        },
    ]);
    graph.node_state[0].hierarchy = Some(HierarchyId(0));
    graph.node_state[1].hierarchy = Some(HierarchyId(0));
    graph.node_state[2].hierarchy = Some(HierarchyId(1));
    for (left, right) in [(0, 1), (1, 2), (2, 3)] {
        graph.node_state[left].nears.insert(right);
        graph.node_state[right].nears.insert(left);
    }
    let initial = rows(&graph);
    let options = SplitOptions {
        include_nears: true,
        traverse_trees: true,
        ..SplitOptions::default()
    };
    let (joined, prior) = graph
        .split_subgraphs_with_new_guard(root, options, Cancellation::None)
        .unwrap();
    assert_eq!(joined.len(), 1);
    prior.restore(&mut graph);

    let mut nears = graph
        .detach_placement_nears(root, Cancellation::None)
        .unwrap();
    let (splits, prior) = graph
        .split_subgraphs_with_new_guard(root, options, Cancellation::None)
        .unwrap();
    assert_eq!(
        splits
            .into_iter()
            .map(|view| graph.view(view).nodes.as_slice())
            .collect::<Vec<_>>(),
        &[&[0, 1][..], &[2][..], &[3][..]]
    );
    prior.restore(&mut graph);
    nears.restore(&mut graph);
    assert_eq!(rows(&graph), initial);
}
