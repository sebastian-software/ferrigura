// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,resource_cancellation}_test.go.

use std::cell::Cell;

use super::*;
use crate::fast_hash::FastHashMap;
use crate::limits::{CancelReason, Cancellation, WorkError, WorkErrorKind, WorkGuard};
use crate::{Edge, Graph, Node};

pub(super) fn arena(count: usize, pairs: &[[usize; 2]]) -> GraphArena {
    let input = Graph {
        direction: None,
        nodes: (0..count)
            .map(|index| Node {
                id: format!("node{index}"),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: 10.0,
                height: 10.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: pairs
            .iter()
            .enumerate()
            .map(|(index, &[from, to])| Edge {
                id: format!("edge{index}"),
                source: format!("node{from}"),
                target: format!("node{to}"),
                source_arrow: false,
                target_arrow: true,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
    for (index, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        node.id = i64::try_from(index + 1).unwrap();
    }
    for (index, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.id = i64::try_from(index + 101).unwrap();
    }
    for (index, state) in arena.node_state.iter_mut().enumerate() {
        state.top_left = Some(Point {
            x: f64::from(u32::try_from(index * 20).unwrap()),
            y: 0.0,
        });
    }
    arena
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "SplitSubgraphs", limit).unwrap()
}

fn make_shared_rows(arena: &mut GraphArena) {
    let root = arena.root();
    let entities = arena.view(root).entities;
    arena.containers_mut(root).insert(Some(2), Vec::new());
    arena.cluster_records.push(ClusterView {
        vessel: Some(3),
        nodes: Default::default(),
        ..ClusterView::default()
    });
    arena
        .tables
        .clusters
        .get_mut(entities.clusters)
        .insert(3, ClusterId(0));
    arena
        .tables
        .trees
        .get_mut(entities.trees)
        .insert(Some(4), Default::default());
    arena.sequence_records.push(SequenceView {
        vessel: Some(5),
        nodes: Default::default(),
        ..SequenceView::default()
    });
    arena.sequences_mut(root).insert(5, SequenceId(0));
}

#[test]
fn copies_each_graph_owned_entity_reference() {
    let mut arena = arena(6, &[]);
    let root = arena.root();
    make_shared_rows(&mut arena);
    arena.view_mut(root).is_root_hierarchy = true;
    arena.view_mut(root).cell_size = 60.0;
    let target = arena.new_view();
    arena.view_mut(target).nodes.push(5);
    arena.view_mut(target).cell_size = 9.0;

    arena.copy_entities_from(target, root);
    assert_eq!(arena.view(target).entities, arena.view(root).entities);
    assert!(arena.view(target).is_root_hierarchy);
    assert_eq!(arena.view(target).cell_size, 9.0);
    assert_eq!(arena.view(target).nodes, [5]);

    arena
        .containers_mut(target)
        .get_mut(&Some(2))
        .unwrap()
        .push(3);
    assert_eq!(arena.containers(root)[&Some(2)], [3]);
    arena.replace_sequences(root, Default::default());
    assert_eq!(arena.sequences(target)[&5], SequenceId(0));
    assert!(arena.sequences(root).is_empty());
    assert_eq!(
        arena.view(target).entities.containers,
        arena.view(root).entities.containers
    );
}

#[test]
fn split_views_share_full_entity_tables_and_own_active_membership() {
    let mut arena = arena(6, &[]);
    let root = arena.root();
    make_shared_rows(&mut arena);
    arena.view_mut(root).nodes.truncate(2);
    arena.ordered_graph.nodes[2].id = 1;
    arena.ordered_graph.nodes[3].id = 2;
    for node in &mut arena.node_state[2..] {
        node.graph = None;
    }
    let (views, prior) = arena
        .split_subgraphs_tracked(root, SplitOptions::default(), &mut work(100))
        .unwrap();
    assert_eq!(views.len(), 2);
    for (node, scope) in views.into_iter().enumerate() {
        assert_eq!(arena.view(scope).nodes, [node]);
        assert_eq!(arena.view(scope).entities, arena.view(root).entities);
        assert_eq!(arena.node_state[node].graph, Some(scope));
        assert_eq!(prior.original_graph(node), Some(Some(root)));
    }
    assert_eq!(prior.original_graph(2), None);
}

#[test]
fn publishes_no_graph_ownership_on_cancellation_or_exhaustion() {
    for (stop, limit, used, polls) in [(0, 1000, 650, 13), (0, 299, 300, 6), (7, 1000, 320, 7)] {
        let mut arena = arena(130, &[]);
        let root = arena.root();
        let poll_count = Cell::new(0);
        let cancel = || {
            poll_count.set(poll_count.get() + 1);
            (poll_count.get() == stop).then_some(CancelReason::Cancelled)
        };
        let mut work =
            WorkGuard::new(Cancellation::Poll(&cancel), "SplitSubgraphs", limit).unwrap();
        let result = arena.split_subgraphs_tracked(root, SplitOptions::default(), &mut work);
        assert_eq!(work.used(), used);
        assert_eq!(poll_count.get(), polls);
        if limit == 299 || stop != 0 {
            let kind = if stop != 0 {
                WorkErrorKind::Cancelled(CancelReason::Cancelled)
            } else {
                WorkErrorKind::Limit(limit)
            };
            assert_eq!(
                result.unwrap_err(),
                SplitError::Work(WorkError {
                    location: "SplitSubgraphs",
                    kind
                }),
            );
            assert_eq!(arena.views.len(), 1);
        } else {
            let (views, journal) = result.unwrap();
            assert_eq!(views.len(), 130);
            for (node, view) in views.into_iter().enumerate() {
                assert_eq!(arena.view(view).nodes, [node]);
                assert_eq!(arena.node_state[node].graph, Some(view));
            }
            journal.restore(&mut arena);
            assert_eq!(arena.views.len(), 131);
        }
        assert!(arena.node_state.iter().all(|node| node.graph == Some(root)));
    }
}

#[test]
fn fixed_view_includes_near_only_nodes_and_journals_their_original_owner() {
    let mut arena = arena(7, &[[1, 4], [0, 2], [0, 2]]);
    let root = arena.root();
    let old = arena.new_view();
    arena.view_mut(root).nodes.truncate(6);
    arena.view_mut(root).edges.push(0);
    arena.view_mut(old).nodes.push(6);
    arena.node_state[6].graph = Some(old);
    arena.node_state[1].nears.insert(6);
    arena.node_state[6].nears.insert(1);
    for (index, id) in [90, 40, 70, 20, 50, 60, 30].into_iter().enumerate() {
        arena.ordered_graph.nodes[index].id = id;
    }
    for index in [1, 3] {
        arena.ordered_graph.nodes[index].fixed_top_left = arena.node_state[index].top_left;
    }
    let mut work = work(1000);
    let (views, journal) = arena
        .split_subgraphs_tracked(
            root,
            SplitOptions {
                include_nears: true,
                ..SplitOptions::default()
            },
            &mut work,
        )
        .unwrap();
    let node_orders: [&[usize]; 3] = [&[1, 4, 6, 3], &[0, 2], &[5]];
    let edge_orders: [&[usize]; 3] = [&[0], &[1, 2], &[]];
    for ((view, nodes), edges) in views.iter().zip(node_orders).zip(edge_orders) {
        assert_eq!(arena.view(*view).nodes, nodes);
        assert_eq!(arena.view(*view).edges, edges);
        for &node in nodes {
            assert_eq!(arena.node_state[node].graph, Some(*view));
        }
    }
    assert_eq!(work.used(), 44);
    assert_eq!(journal.original_graph(6), Some(Some(old)));
    journal.restore(&mut arena);
    assert_eq!(arena.node_state[6].graph, Some(old));
    for node in &arena.node_state[..6] {
        assert_eq!(node.graph, Some(root));
    }
    assert_eq!(arena.view(views[0]).nodes, [1, 4, 6, 3]);
}

#[test]
fn tree_traversal_keeps_attached_edges_and_omits_tree_only_nodes() {
    let mut arena = arena(6, &[[0, 4], [4, 5], [5, 3]]);
    let root = arena.root();
    arena.view_mut(root).nodes.truncate(4);
    arena.ordered_graph.nodes[2].parent = Some(1);
    arena.containers_mut(root).insert(Some(1), vec![2]);
    arena.tree_records.extend([
        TreeView {
            node: 4,
            parent: None,
            children: vec![TreeId(1)].into(),
            sentinel_edge: Some(0),
            orientation: None,
        },
        TreeView {
            node: 5,
            parent: Some(TreeId(0)),
            children: Default::default(),
            sentinel_edge: Some(1),
            orientation: None,
        },
    ]);
    let entities = arena.view(root).entities;
    arena
        .tables
        .trees
        .get_mut(entities.trees)
        .insert(Some(0), vec![TreeId(0)].into());
    let node_to_tree = arena
        .tables
        .node_to_tree
        .insert(FastHashMap::from_iter([(4, TreeId(0)), (5, TreeId(1))]));
    arena.view_mut(root).entities.node_to_tree = Some(node_to_tree);

    let mut work = work(1000);
    let (views, journal) = arena
        .split_subgraphs_tracked(
            root,
            SplitOptions {
                include_containers: true,
                traverse_trees: true,
                ..SplitOptions::default()
            },
            &mut work,
        )
        .unwrap();
    assert_eq!(work.used(), 123);
    assert_eq!(views.len(), 2);
    assert_eq!(arena.view(views[0]).nodes, [0, 3]);
    assert_eq!(arena.view(views[0]).edges, [0, 2]);
    assert_eq!(arena.view(views[1]).nodes, [1, 2]);
    assert!(arena.view(views[1]).edges.is_empty());
    for node in [4, 5] {
        assert_eq!(journal.original_graph(node), None);
        assert_eq!(arena.node_state[node].graph, Some(root));
    }
}

#[test]
fn tracked_graph_splitting_preserves_source_breadth_first_order() {
    for (count, edges, expected) in [
        (4, &[[0, 1], [2, 3]][..], vec![vec![0, 1], vec![2, 3]]),
        (
            8,
            &[[0, 1], [1, 2], [0, 3], [4, 5]][..],
            vec![vec![0, 1, 3, 2], vec![4, 5], vec![6], vec![7]],
        ),
    ] {
        let mut arena = arena(count, edges);
        let (views, _) = arena
            .split_subgraphs_tracked(
                arena.root(),
                SplitOptions {
                    include_nears: true,
                    ..SplitOptions::default()
                },
                &mut work(1000),
            )
            .unwrap();
        let order = views
            .iter()
            .map(|&view| &arena.view(view).nodes)
            .collect::<Vec<_>>();
        assert_eq!(order, expected.iter().collect::<Vec<_>>());
    }
}

#[test]
fn tracked_graph_splitting_includes_nears_only_when_requested() {
    let mut arena = arena(4, &[]);
    for (a, b) in [(0, 1), (1, 2), (2, 3)] {
        arena.node_state[a].nears.insert(b);
        arena.node_state[b].nears.insert(a);
    }
    let root = arena.root();
    let (views, _) = arena
        .split_subgraphs_tracked(
            root,
            SplitOptions {
                include_nears: true,
                ..SplitOptions::default()
            },
            &mut work(1000),
        )
        .unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(arena.view(views[0]).nodes, [0, 1, 2, 3]);
    let (separate, journal) = arena
        .split_subgraphs_tracked(root, SplitOptions::default(), &mut work(1000))
        .unwrap();
    assert_eq!(separate.len(), 4);
    for (node, active) in separate.into_iter().enumerate() {
        assert_eq!(arena.view(active).nodes, [node]);
        assert_eq!(journal.original_graph(node), Some(Some(views[0])));
    }
}

#[test]
fn tracked_graph_splitting_deduplicates_reference_to_one_edge() {
    let mut arena = arena(2, &[[0, 1]]);
    let root = arena.root();
    arena.view_mut(root).edges.push(0);
    let (views, _) = arena
        .split_subgraphs_tracked(root, SplitOptions::default(), &mut work(100))
        .unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(arena.view(views[0]).edges, [0]);
}

#[test]
fn split_wrapper_checks_cancellation_with_source_poll_order() {
    for (stop, expected_polls) in [(0, 154), (2, 2), (149, 149)] {
        let mut arena = arena(130, &[]);
        let root = arena.root();
        arena.containers_mut(root).clear();
        let calls = Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            (calls.get() == stop).then_some(CancelReason::Cancelled)
        };
        let result =
            arena.split_subgraphs(root, SplitOptions::default(), Cancellation::Poll(&cancel));
        assert_eq!(calls.get(), expected_polls);
        if stop == 0 {
            assert_eq!(result.unwrap().len(), 130);
            assert!(arena.node_state.iter().all(|node| node.graph != Some(root)));
            continue;
        }
        let cancelled = WorkError {
            location: "SplitSubgraphs",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        };
        if stop == 2 {
            assert_eq!(
                result,
                Err(SplitError::Preflight(
                    super::preflight::PreflightError::Work(cancelled)
                ))
            );
        } else {
            assert_eq!(result, Err(SplitError::Work(cancelled)));
        }
        assert_eq!(arena.views.len(), 1);
        assert!(arena.node_state.iter().all(|node| node.graph == Some(root)));
    }
}

#[test]
fn split_wrapper_validates_source_graph_and_work_limits() {
    let count = crate::layout_graph::MAX_NODES;
    let mut arena = arena(count, &[]);
    let root = arena.root();
    arena.containers_mut(root).clear();
    let mut excess = arena.ordered_graph.nodes[0].clone();
    excess.id = 0;
    arena.ordered_graph.nodes.push(excess);
    arena.node_state.push(NodeState {
        graph: Some(root),
        ..NodeState::default()
    });
    arena.view_mut(root).nodes.push(count);
    assert_eq!(
        arena.split_subgraphs(root, SplitOptions::default(), Cancellation::None),
        Err(SplitError::Preflight(
            super::preflight::PreflightError::NodeLimit
        )),
    );
    let mut work = work(2);
    assert!(work.step().is_ok());
    assert!(work.step().is_ok());
    assert_eq!(work.step().unwrap_err().kind, WorkErrorKind::Limit(2));
}

mod node_contracts;
