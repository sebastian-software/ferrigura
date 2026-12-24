// SPDX-License-Identifier: MPL-2.0

use super::{super::tests::arena, *};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

mod overlap_work;

#[test]
fn source_move_feasibility_distinguishes_occupied_sized_and_padded_positions() {
    let mut arena = arena(2, &[]);
    arena.node_state[0].top_left = Some(Point { x: 5.0, y: 5.0 });
    arena.node_state[1].top_left = Some(Point {
        x: -1000.0,
        y: -1000.0,
    });
    let mut work =
        OptimizationWorkGuard::new(Cancellation::None, "CanMove", MAX_OPTIMIZATION_WORK_UNITS)
            .unwrap();
    for (node, coordinate, sized, expected) in [
        (1, 5.0, false, false),
        (1, 0.0, false, true),
        (1, 0.0, true, false),
        (1, 20.0, true, false),
        (1, 35.0, true, true),
        (0, 5.0, true, true),
        (0, 5.0, false, true),
    ] {
        assert_eq!(
            arena.optimizer_can_move(
                node,
                Point {
                    x: coordinate,
                    y: coordinate
                },
                sized,
                &mut work
            ),
            Ok(expected)
        );
    }
}

#[test]
fn guarded_optimizer_move_handles_ten_thousand_nested_nodes_iteratively() {
    let mut arena = arena(MAX_NODES, &[]);
    let view = arena.root();
    for slot in 0..MAX_NODES {
        let coordinate = f64::from(u32::try_from(slot).unwrap());
        arena.node_state[slot].top_left = Some(Point {
            x: coordinate,
            y: coordinate,
        });
        if slot > 0 {
            arena.node_state[slot - 1].is_container = true;
            arena.ordered_graph.nodes[slot].parent = Some(slot - 1);
            arena
                .containers_mut(view)
                .insert(Some(slot - 1), vec![slot]);
        }
    }
    let mut work = OptimizationWorkGuard::new(
        Cancellation::None,
        "MoveNodeAbs",
        MAX_OPTIMIZATION_WORK_UNITS,
    )
    .unwrap();
    arena
        .optimizer_move_node_abs(0, Point { x: 10.0, y: 20.0 }, &mut work)
        .unwrap();
    let last = f64::from(u32::try_from(MAX_NODES - 1).unwrap());
    assert_eq!(
        arena.node_state[MAX_NODES - 1].top_left,
        Some(Point {
            x: last + 10.0,
            y: last + 20.0
        })
    );
    assert_eq!(work.used(), 4 * (MAX_NODES as u64 - 1));
}

#[test]
fn optimizer_move_work_exhaustion_reverts_the_parent_mid_mutation() {
    let mut arena = arena(2, &[]);
    let view = arena.root();
    arena.node_state[0].is_container = true;
    arena.ordered_graph.nodes[1].parent = Some(0);
    arena.containers_mut(view).insert(Some(0), vec![1]);
    arena.node_state[1].top_left = Some(Point { x: 5.0, y: 5.0 });
    let before: Vec<_> = arena.node_state.iter().map(|node| node.top_left).collect();
    let mut work = OptimizationWorkGuard::new(Cancellation::None, "MoveNodeAbs", 3).unwrap();
    assert_eq!(
        arena.optimizer_move_node_abs(0, Point { x: 100.0, y: 100.0 }, &mut work),
        Err(Error::WorkLimit)
    );
    assert_eq!(work.used(), 3);
    assert_eq!(
        arena
            .node_state
            .iter()
            .map(|node| node.top_left)
            .collect::<Vec<_>>(),
        before
    );
    let mut work = OptimizationWorkGuard::new(Cancellation::None, "MoveNodeAbs", 4).unwrap();
    arena
        .optimizer_move_node_abs(0, Point { x: 100.0, y: 100.0 }, &mut work)
        .unwrap();
    assert_eq!(
        arena.node_state[1].top_left,
        Some(Point { x: 105.0, y: 105.0 })
    );
}

#[test]
fn optimizer_ancestry_hostile_depth_is_iterative() {
    let mut graph = arena(MAX_NODES, &[]);
    for (slot, node) in graph.ordered_graph.nodes.iter_mut().enumerate().skip(1) {
        node.parent = Some(slot - 1);
    }
    let mut work =
        OptimizationWorkGuard::new(Cancellation::None, "test", MAX_NODES as u64).unwrap();
    assert_eq!(
        graph.optimizer_is_descendant_of(Some(MAX_NODES - 1), Some(0), &mut work),
        Ok(true)
    );
    assert_eq!(work.used(), MAX_NODES as u64);
}

#[test]
fn optimizer_ancestry_uses_raw_memberships_even_for_inactive_vessels() {
    use crate::layout_graph::source_views::{ClusterId, ClusterView, SequenceId, SequenceView};

    let mut graph = arena(4, &[]);
    graph.ordered_graph.nodes[0].parent = Some(1);
    graph.node_state[0].cluster = Some(ClusterId(0));
    graph.node_state[0].sequence = Some(SequenceId(0));
    graph.node_state[2].graph = None;
    graph.node_state[3].graph = None;
    graph.cluster_records.push(ClusterView {
        vessel: Some(2),
        ..Default::default()
    });
    graph.sequence_records.push(SequenceView {
        vessel: Some(3),
        ..Default::default()
    });
    let reaches = |graph: &super::GraphArena, target| {
        let mut work = OptimizationWorkGuard::new(Cancellation::None, "test", 3).unwrap();
        let result = graph.optimizer_is_descendant_of(Some(0), target, &mut work);
        (result, work.used())
    };
    assert_eq!(reaches(&graph, Some(1)), (Ok(true), 2));
    graph.ordered_graph.nodes[0].parent = None;
    assert_eq!(reaches(&graph, Some(2)), (Ok(true), 2));
    graph.cluster_records[0].vessel = None;
    assert_eq!(reaches(&graph, Some(3)), (Ok(false), 2));
    graph.node_state[0].cluster = None;
    assert_eq!(reaches(&graph, Some(3)), (Ok(true), 2));
    graph.ordered_graph.nodes[3].parent = Some(0);
    assert_eq!(reaches(&graph, None), (Err(Error::InvalidGraph.into()), 3));
}

#[test]
fn source_sizeless_admission_rejects_isolated_fixed_and_tree_nodes() {
    use crate::layout_graph::source_views::{TreeId, TreeView};

    let mut graph = arena(5, &[[2, 1], [3, 1]]);
    for state in &mut graph.node_state {
        state.top_left = None;
    }
    let view = graph.root();
    let check = |graph: &super::GraphArena, slot| {
        let mut work = OptimizationWorkGuard::new(Cancellation::None, "test", 100).unwrap();
        let result = graph.optimizer_can_optimize_sizeless(view, slot, &mut work);
        (result, work.used())
    };
    assert_eq!(check(&graph, 0), (Ok(false), 0));
    graph.ordered_graph.nodes[0].fixed_top_left = Some(Point { x: 10.0, y: 10.0 });
    assert_eq!(check(&graph, 0), (Ok(false), 0));
    graph.tree_records.push(TreeView {
        node: 2,
        parent: None,
        children: Default::default(),
        sentinel_edge: None,
        orientation: None,
    });
    graph.replace_node_to_tree(view, [(2, TreeId(0))].into_iter().collect());
    assert_eq!(check(&graph, 2), (Ok(false), 0));
    assert_eq!(check(&graph, 3), (Ok(true), 0));
    graph.node_state[4].nears.insert(0);
    assert_eq!(check(&graph, 4), (Ok(true), 3));
}

#[test]
fn source_sizeless_setup_polls_validation_admission_and_finish() {
    use crate::limits::CancelReason;
    use std::cell::Cell;

    let mut graph = arena(65, &[[63, 62]]);
    graph.node_state[1].nears.insert(0);
    let view = graph.root();
    for cancel_at in [0, 1, 2, 3, 4] {
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            (polls.get() == cancel_at).then_some(CancelReason::Cancelled)
        };
        let result = graph.prepare_sizeless_optimizer(view, Cancellation::Poll(&poll));
        if cancel_at == 0 {
            let admitted: Vec<_> = result
                .unwrap()
                .into_iter()
                .enumerate()
                .filter_map(|(slot, admit)| admit.then_some(slot))
                .collect();
            assert_eq!(admitted, [1, 62, 63]);
            assert_eq!(polls.get(), 4);
        } else {
            assert_eq!(
                result,
                Err(GuardedOptimizerError::Work(OptimizationError {
                    location: "sizelessOptimizer.setup",
                    kind: OptimizationErrorKind::Cancelled(CancelReason::Cancelled),
                }))
            );
            assert_eq!(polls.get(), cancel_at);
        }
    }
    graph.node_state[0].graph = None;
    assert_eq!(
        graph.prepare_sizeless_optimizer(view, Cancellation::None),
        Err(Error::InvalidGraph.into())
    );
}

#[test]
fn sized_optimizer_preserves_large_parallel_edge_requirements() {
    use crate::layout_graph::source_views::SourceEdgeAbduction;

    let mut graph = arena(2, &[[0, 1]; 256]);
    let view = graph.root();
    graph.view_mut(view).cell_size = 100.0;
    graph.ordered_graph.nodes[0].width = 50.0;
    graph.ordered_graph.nodes[0].height = 50.0;
    graph.ordered_graph.nodes[1].width = 50.0;
    graph.ordered_graph.nodes[1].height = 50.0;
    graph.node_state[0].top_left = Some(Point { x: 0.0, y: 0.0 });
    graph.node_state[1].top_left = Some(Point { x: 100.0, y: 0.0 });
    for edge in &mut graph.ordered_graph.edges {
        edge.min_width = 5000.0;
        edge.min_height = 6000.0;
    }
    for (abductions, expected) in [
        (vec![], 256),
        (
            vec![SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge: 0,
                original_from: Some(0),
                original_to: None,
                current_from: Some(0),
                current_to: Some(1),
            }],
            255,
        ),
    ] {
        assert_eq!(
            graph.prepare_sized_optimizer(view, None, &abductions, 0, Cancellation::None),
            Ok(None)
        );
        for (node, peer) in [(0, 1), (1, 0)] {
            let requirement = graph.node_state[node].long_distance_neighbors[&peer];
            assert_eq!(
                (
                    requirement.edge_count,
                    requirement.max_width,
                    requirement.max_height
                ),
                (expected, 5000, 6000)
            );
        }
    }
}

#[test]
fn optimizer_setup_honors_cancelled_context_at_both_source_locations() {
    use crate::limits::CancelReason;

    let mut graph = arena(2, &[[0, 1]]);
    let view = graph.root();
    graph.view_mut(view).cell_size = 40.0;
    let reason = || Some(CancelReason::Cancelled);
    let cancellation = Cancellation::Poll(&reason);
    for (location, error) in [
        (
            "LocalOptimizeSetup",
            graph
                .prepare_sized_optimizer(view, None, &[], 0, cancellation)
                .unwrap_err(),
        ),
        (
            "sizelessOptimizer.setup",
            graph
                .prepare_sizeless_optimizer(view, cancellation)
                .unwrap_err(),
        ),
    ] {
        assert_eq!(
            error,
            GuardedOptimizerError::Work(OptimizationError {
                location,
                kind: OptimizationErrorKind::Cancelled(CancelReason::Cancelled),
            })
        );
    }
}
