// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/{nears,proximity}_test.go.

use std::cell::Cell;

use super::super::{HierarchyId, HierarchyView, tests::arena};
use super::*;
use crate::fast_hash::FastHashSet;
use crate::limits::{CancelReason, WorkErrorKind};

fn connect(from: usize, uncle: usize) -> SourceEdgeAbduction {
    SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge: usize::MAX,
        original_from: Some(from),
        original_to: None,
        current_from: None,
        current_to: Some(uncle),
    }
}

fn children(arena: &mut GraphArena, parent: Option<usize>, nodes: &[usize]) {
    for &node in nodes {
        arena.ordered_graph.nodes[node].parent = parent;
    }
    if let Some(parent) = parent {
        arena.node_state[parent].is_container = true;
    }
    arena
        .containers_mut(arena.root())
        .insert(parent, nodes.to_vec());
}

fn direct(extra: usize) -> (GraphArena, [SourceEdgeAbduction; 2]) {
    let mut graph = arena(4 + extra, &[[0, 2], [1, 2]]);
    children(&mut graph, None, &[3, 2]);
    let mut direct = vec![0, 1];
    direct.extend(4..4 + extra);
    children(&mut graph, Some(3), &direct);
    (graph, [connect(0, 2), connect(1, 2)])
}

fn nested() -> (GraphArena, [SourceEdgeAbduction; 3]) {
    let mut graph = arena(6, &[[0, 5], [1, 5], [2, 5]]);
    children(&mut graph, None, &[4, 5]);
    children(&mut graph, Some(4), &[0, 3]);
    children(&mut graph, Some(3), &[1, 2]);
    (graph, [connect(0, 5), connect(1, 5), connect(2, 5)])
}

fn hierarchy(arena: &mut GraphArena, nodes: [usize; 2]) {
    let id = HierarchyId(arena.hierarchy_records.len());
    let levels = nodes.into_iter().zip(0..).collect();
    arena.hierarchy_records.push(HierarchyView {
        levels,
        level_count: nodes.len(),
    });
    for node in nodes {
        arena.node_state[node].hierarchy = Some(id);
    }
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "AssignNears", limit).unwrap()
}

fn neighbors(graph: &GraphArena, slot: usize) -> &FastHashSet<usize> {
    &graph.node_state[slot].nears
}

#[test]
fn assign_nears_groups_siblings_connected_to_same_uncle() {
    let (mut graph, abductions) = direct(0);
    graph
        .assign_nears(graph.root(), Some(3), &abductions, Cancellation::None)
        .unwrap();
    assert!(neighbors(&graph, 0).contains(&1));
    assert!(neighbors(&graph, 1).contains(&0));
    assert!(neighbors(&graph, 2).is_empty());
}

#[test]
fn assign_nears_groups_the_direct_children_of_nested_endpoints() {
    let (mut graph, abductions) = nested();
    graph
        .assign_nears(graph.root(), Some(4), &abductions, Cancellation::None)
        .unwrap();
    assert!(neighbors(&graph, 0).contains(&3));
    assert!(neighbors(&graph, 3).contains(&0));
    assert!(neighbors(&graph, 5).is_empty());
}

#[test]
fn assign_nears_skips_hierarchy_members() {
    let (mut graph, abductions) = direct(0);
    hierarchy(&mut graph, [0, 1]);
    graph
        .assign_nears(graph.root(), Some(3), &abductions, Cancellation::None)
        .unwrap();
    assert!(neighbors(&graph, 0).is_empty());
    assert!(neighbors(&graph, 1).is_empty());
}

#[test]
fn assign_nears_keeps_direct_children_near_under_a_hierarchy() {
    let (mut graph, abductions) = nested();
    hierarchy(&mut graph, [1, 2]);
    graph
        .assign_nears(graph.root(), Some(4), &abductions, Cancellation::None)
        .unwrap();
    assert!(neighbors(&graph, 0).contains(&3));
    assert!(neighbors(&graph, 3).contains(&0));
    assert!(!neighbors(&graph, 1).contains(&2));
    assert!(!neighbors(&graph, 2).contains(&1));
}

#[test]
fn assign_nears_prioritizes_first_child_owning_either_endpoint() {
    let (mut graph, mut abductions) = direct(257);
    children(&mut graph, None, &[3, 2, 4]);
    graph
        .containers_mut(graph.root())
        .get_mut(&Some(3))
        .unwrap()
        .remove(2);
    abductions[0] = SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge: usize::MAX,
        original_from: Some(1),
        original_to: Some(0),
        current_from: Some(2),
        current_to: Some(4),
    };
    graph
        .assign_nears_guarded(
            graph.root(),
            Some(3),
            abductions.iter().map(Some),
            &mut work(100),
        )
        .unwrap();
    assert!(neighbors(&graph, 0).contains(&1));
}

#[test]
fn assign_nears_uses_the_shallow_path_on_wide_direct_siblings() {
    let (mut graph, abductions) = direct(128);
    let children = graph
        .containers_mut(graph.root())
        .get_mut(&Some(3))
        .unwrap();
    children.swap(0, 128);
    children.swap(1, 129);
    graph
        .assign_nears_guarded(
            graph.root(),
            Some(3),
            abductions.iter().map(Some),
            &mut work(300),
        )
        .unwrap();
    assert!(neighbors(&graph, 0).contains(&1));
}

#[test]
fn assign_nears_work_limit_preserves_live_maps() {
    let (mut graph, abductions) = direct(0);
    let mut guard = work(1);
    let error = graph.assign_nears_guarded(
        graph.root(),
        Some(3),
        abductions.iter().map(Some),
        &mut guard,
    );
    assert_eq!(
        error,
        Err(AssignNearsError::Work(WorkError {
            location: "AssignNears",
            kind: WorkErrorKind::Limit(1),
        }))
    );
    assert_eq!(guard.used(), 2);
    assert!(neighbors(&graph, 0).is_empty());
    assert!(neighbors(&graph, 1).is_empty());
}

#[test]
fn assign_nears_rolls_back_after_publishing_the_first_map() {
    let (mut graph, abductions) = direct(0);
    let root = graph.root();
    let error = WorkError {
        location: "AssignNears",
        kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
    };
    let checks = Cell::new(0);
    let cancel = || {
        checks.set(checks.get() + 1);
        (checks.get() == 3).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        graph.assign_nears(root, Some(3), &abductions, Cancellation::Poll(&cancel)),
        Err(AssignNearsError::Work(error))
    );
    assert_eq!(checks.get(), 3);
    assert!(neighbors(&graph, 0).is_empty());
    assert!(neighbors(&graph, 1).is_empty());
    graph
        .assign_nears(root, Some(3), &abductions, Cancellation::None)
        .unwrap();
    assert!(neighbors(&graph, 0).contains(&1));
    assert!(neighbors(&graph, 1).contains(&0));

    let original_pointer = std::ptr::from_ref(neighbors(&graph, 0).iter().next().unwrap());
    let original_capacity = neighbors(&graph, 0).capacity();
    let replacements = vec![
        (0, FastHashSet::from_iter([2])),
        (1, FastHashSet::from_iter([2])),
    ];
    assert_eq!(
        commit_nears(&mut graph.node_state, replacements, |states| {
            assert_eq!(states[0].nears, FastHashSet::from_iter([2]));
            assert_eq!(states[1].nears, FastHashSet::from_iter([0]));
            Err(error)
        }),
        Err(error)
    );
    assert_eq!(neighbors(&graph, 0).capacity(), original_capacity);
    assert_eq!(
        std::ptr::from_ref(neighbors(&graph, 0).iter().next().unwrap()),
        original_pointer
    );
}

#[test]
fn assign_nears_rejects_a_nil_abduction_even_with_one_child() {
    let mut graph = arena(2, &[]);
    children(&mut graph, Some(0), &[1]);
    let mut guard = work(10);
    assert_eq!(
        graph.assign_nears_guarded(graph.root(), Some(0), [None].into_iter(), &mut guard),
        Err(AssignNearsError::MissingAbduction),
    );
    assert_eq!(guard.used(), 1);
}

#[test]
fn assign_nears_groups_rebound_siblings_and_preserves_preemptive_cancellation() {
    let mut graph = arena(4, &[]);
    children(&mut graph, None, &[0, 3]);
    children(&mut graph, Some(0), &[1, 2]);
    let abductions = [1, 2].map(|node| SourceEdgeAbduction {
        current_from: Some(0),
        ..connect(node, 3)
    });
    graph
        .assign_nears(graph.root(), Some(0), &abductions, Cancellation::None)
        .unwrap();
    assert!(neighbors(&graph, 1).contains(&2));
    assert!(neighbors(&graph, 2).contains(&1));

    let mut graph = arena(1, &[]);
    let before = neighbors(&graph, 0).clone();
    assert_eq!(
        graph.assign_nears(
            graph.root(),
            None,
            &[],
            Cancellation::Poll(&|| Some(CancelReason::Cancelled)),
        ),
        Err(AssignNearsError::Work(WorkError {
            location: "AssignNears",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        }))
    );
    assert_eq!(neighbors(&graph, 0), &before);
}

#[test]
fn assign_nears_matches_every_direct_nested_and_wide_work_threshold() {
    for (case, minimum) in [(0, 10), (1, 29), (2, 266)] {
        for limit in 0..=minimum + 1 {
            let (mut graph, root, first, second, edges) = match case {
                1 => {
                    let (graph, edges) = nested();
                    (graph, 4, 0, 3, edges.to_vec())
                }
                2 => {
                    let (mut graph, edges) = direct(128);
                    let children = graph
                        .containers_mut(graph.root())
                        .get_mut(&Some(3))
                        .unwrap();
                    children.swap(0, 128);
                    children.swap(1, 129);
                    (graph, 3, 0, 1, edges.to_vec())
                }
                _ => {
                    let (graph, edges) = direct(0);
                    (graph, 3, 0, 1, edges.to_vec())
                }
            };
            let view = graph.root();
            let mut work = work(limit);
            let actual =
                graph.assign_nears_guarded(view, Some(root), edges.iter().map(Some), &mut work);
            if limit < minimum {
                assert!(
                    matches!(actual, Err(AssignNearsError::Work(WorkError { kind: WorkErrorKind::Limit(limited), .. })) if limited == limit)
                );
                assert_eq!(work.used(), limit + 1);
                assert!(neighbors(&graph, first).is_empty());
                assert!(neighbors(&graph, second).is_empty());
            } else {
                assert_eq!(actual, Ok(()));
                assert_eq!(work.used(), minimum);
                assert_eq!(neighbors(&graph, first), &FastHashSet::from_iter([second]));
                assert_eq!(neighbors(&graph, second), &FastHashSet::from_iter([first]));
            }
        }
    }
}
