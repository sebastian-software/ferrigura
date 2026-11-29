// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{gapreduction,gap_noop_replay}_test.go.

use super::*;
use crate::{
    Point,
    layout_graph::source_views::{gap_normalization::body, tests::arena},
};

mod atomicity;
mod source_replay;

const HORIZONTAL_FORWARD: GapReduction = GapReduction {
    axis: CompactionAxis::Horizontal,
    direction: GapDirection::Forward,
    recover_symmetry: true,
};

fn positioned(bounds: &[[f64; 4]], pairs: &[[usize; 2]]) -> GraphArena {
    let mut arena = arena(bounds.len(), pairs);
    let view = arena.root();
    arena.containers_mut(view).clear();
    for (slot, &[x, y, width, height]) in bounds.iter().enumerate() {
        arena.node_state[slot].top_left = Some(Point { x, y });
        [
            arena.ordered_graph.nodes[slot].width,
            arena.ordered_graph.nodes[slot].height,
        ] = [width, height];
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.target_arrow = false;
    }
    arena
}

fn run_passes(arena: &mut GraphArena, passes: &[GapReduction], noops: &mut NoopReplay) -> i64 {
    let view = arena.root();
    let cancellation = Cancellation::None;
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK).unwrap();
    let mut transaction = arena
        .begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..PlacementTransactionOptions::default()
            },
            &mut work,
        )
        .unwrap();
    let mut costs = PlacementCostRollback::new(arena, view);
    let mut stage = GapStage {
        view,
        transaction: &mut transaction,
        costs: &mut costs,
        noops: std::mem::replace(noops, NoopReplay::new(false)),
        cancellation,
    };
    for &options in passes {
        let nodes = arena.view(view).nodes.clone();
        stage.pass(arena, &nodes, options, &mut work).unwrap();
    }
    *noops = stage.noops;
    work.used()
}

#[test]
fn source_gap_normalization_basic_pulls_one_neighbor_to_the_ideal_gap() {
    let mut graph = positioned(
        &[[0.0, 0.0, 10.0, 10.0], [1000.0, 0.0, 10.0, 10.0]],
        &[[0, 1]],
    );
    run_passes(
        &mut graph,
        &[HORIZONTAL_FORWARD],
        &mut NoopReplay::new(true),
    );
    assert_eq!(
        body(&graph, 1).unwrap().x,
        body(&graph, 0).unwrap().right() + 150.0
    );
}

#[test]
fn source_gap_normalization_both_axes_leave_the_isolated_node_alone() {
    let mut graph = positioned(
        &[
            [0.0, 0.0, 10.0, 10.0],
            [1000.0, 0.0, 10.0, 10.0],
            [1000.0, 1000.0, 10.0, 10.0],
        ],
        &[[0, 1]],
    );
    run_passes(
        &mut graph,
        &[
            HORIZONTAL_FORWARD,
            GapReduction {
                axis: CompactionAxis::Vertical,
                ..HORIZONTAL_FORWARD
            },
        ],
        &mut NoopReplay::new(true),
    );
    assert_eq!(
        body(&graph, 1).unwrap().x,
        body(&graph, 0).unwrap().right() + 150.0
    );
    assert_eq!(graph.node_state[1].top_left.unwrap().y, 0.0);
    assert_eq!(
        graph.node_state[2].top_left,
        Some(Point {
            x: 1000.0,
            y: 1000.0
        })
    );
}

#[test]
fn source_gap_normalization_moves_connected_subgraph_together() {
    let mut graph = positioned(
        &[
            [0.0, 0.0, 10.0, 100.0],
            [1000.0, 0.0, 10.0, 10.0],
            [2000.0, 0.0, 10.0, 10.0],
        ],
        &[[0, 1], [0, 2], [1, 2]],
    );
    let original = body(&graph, 2).unwrap().x - body(&graph, 1).unwrap().x;
    run_passes(
        &mut graph,
        &[HORIZONTAL_FORWARD],
        &mut NoopReplay::new(true),
    );
    assert_eq!(
        body(&graph, 1).unwrap().x,
        body(&graph, 0).unwrap().right() + 150.0
    );
    assert_eq!(original, 1000.0);
    assert_eq!(
        body(&graph, 2).unwrap().x - body(&graph, 1).unwrap().x,
        original
    );
}

#[test]
fn source_gap_normalization_with_container_preserves_its_original_coverage() {
    let mut graph = positioned(
        &[
            [100.0, 100.0, 10.0, 100.0],
            [1000.0, 100.0, 10.0, 10.0],
            [0.0, 0.0, 2000.0, 3000.0],
        ],
        &[[0, 1]],
    );
    let view = graph.root();
    graph
        .containers_mut(view)
        .extend([(None, vec![2]), (Some(2), vec![0, 1])]);
    graph
        .normalize_source_gaps(view, Cancellation::None)
        .unwrap();
    let a = body(&graph, 0).unwrap();
    let b = body(&graph, 1).unwrap();
    let frame = body(&graph, 2).unwrap();
    assert_eq!([a.x, a.y, b.x], [100.0, 100.0, a.right() + 150.0]);
    assert_eq!(
        [frame.x, frame.y, frame.width, frame.height],
        [0.0, 0.0, 2000.0, 3000.0]
    );
    for node in [a, b] {
        assert!(node.x >= frame.x && node.y >= frame.y);
        assert!(node.right() <= frame.right() && node.bottom() <= frame.bottom());
    }
}

#[test]
fn source_gap_container_expansion_keeps_the_neighbor_outside() {
    let mut graph = positioned(
        &[
            [100.0, 100.0, 10.0, 10.0],
            [90.0, 90.0, 30.0, 30.0],
            [130.0, 90.0, 10.0, 10.0],
        ],
        &[],
    );
    let view = graph.root();
    graph
        .containers_mut(view)
        .extend([(None, vec![1, 2]), (Some(1), vec![0])]);
    graph
        .normalize_source_gaps(view, Cancellation::None)
        .unwrap();
    let frame = body(&graph, 1).unwrap();
    let outside = body(&graph, 2).unwrap();
    assert!(outside.x < frame.x || outside.x > frame.right());
}

#[test]
fn source_gap_noop_replay_preserves_work_and_uses_the_fixed_point() {
    let bounds = [
        [0.0, 0.0, 20.0, 20.0],
        [220.0, 0.0, 20.0, 20.0],
        [440.0, 0.0, 20.0, 20.0],
        [660.0, 0.0, 20.0, 20.0],
        [880.0, 0.0, 20.0, 20.0],
        [1100.0, 0.0, 20.0, 20.0],
        [1320.0, 0.0, 20.0, 20.0],
        [1540.0, 0.0, 20.0, 20.0],
    ];
    let mut graph = positioned(&bounds, &[]);
    let view = graph.root();
    let mut replay = NoopReplay::new(true);
    let mut baseline = NoopReplay::new(false);
    let reused_units = run_passes(&mut graph, &[HORIZONTAL_FORWARD], &mut replay);
    let raw_units = run_passes(&mut graph, &[HORIZONTAL_FORWARD], &mut baseline);
    assert!(replay.replayable());
    assert_eq!(replay.streak, 2);
    assert_eq!(replay.replayed, bounds.len() - 2);
    assert_eq!(reused_units, raw_units);
    assert_eq!(
        graph.view(view).nodes,
        (0..bounds.len()).collect::<Vec<_>>()
    );
}
