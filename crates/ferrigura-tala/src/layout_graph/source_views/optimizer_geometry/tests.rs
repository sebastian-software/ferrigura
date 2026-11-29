// SPDX-License-Identifier: MPL-2.0

use super::{super::tests::arena, *};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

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
