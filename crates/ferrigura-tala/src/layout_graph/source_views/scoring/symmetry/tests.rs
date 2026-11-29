// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{symmetry,symmetry_frames,edge_length_runtime}_test.go.

use std::cell::Cell;

use super::*;
use crate::Point;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, WorkErrorKind};

fn set_body(arena: &mut GraphArena, slot: usize, [x, y, width, height]: [f64; 4]) {
    arena.node_state[slot].top_left = Some(Point { x, y });
    arena.ordered_graph.nodes[slot].width = width;
    arena.ordered_graph.nodes[slot].height = height;
}

#[test]
fn source_local_symmetry_includes_live_unmatched_neighbor_credit() {
    let mut arena = arena(4, &[[0, 2], [1, 2], [0, 3]]);
    let view = arena.root();
    arena.containers_mut(view).clear();
    arena.view_mut(view).cell_size = 10.0;
    arena.ordered_graph.nodes[3].id = arena.ordered_graph.nodes[0].id;
    arena.ordered_graph.nodes[0].incident_edges.pop();
    let mut expected = vec![
        (
            [[0.0, 2.0], [0.0, 10.0], [0.0, 4.0], [30.0, 30.0]],
            [0.0, 0.0, 0.0, 0.0],
        ),
        (
            [[0.0, 2.0], [0.0, 10.0], [0.0, 6.0], [30.0, 30.0]],
            [1.0, 1.0, 1.0, 0.0],
        ),
        (
            [[0.0, 0.0], [10.0, 10.0], [0.0, 10.0], [30.0, 30.0]],
            [0.0, 0.0, 0.0, 0.0],
        ),
        (
            [[0.0, 10.0], [20.0, 10.0], [10.0, 0.0], [30.0, 30.0]],
            [0.25, 0.25, 0.25, 0.0],
        ),
    ];
    for (positions, scores) in expected.drain(..) {
        for (slot, [x, y]) in positions.into_iter().enumerate() {
            set_body(&mut arena, slot, [x, y, 5.0, 5.0]);
        }
        for (node, &score) in scores.iter().take(3).enumerate() {
            assert_eq!(
                arena
                    .source_node_symmetry(node, None, Cancellation::None)
                    .unwrap(),
                score
            );
        }
    }
    arena.ordered_graph.nodes[0].incident_edges.push(2);
    for (node, score) in [0.125, 0.25, 0.25, 0.0].into_iter().enumerate() {
        assert_eq!(
            arena
                .source_node_symmetry(node, None, Cancellation::None)
                .unwrap(),
            score
        );
    }
}

#[test]
fn native_pair_scan_observes_cancellation_before_any_pair_is_published() {
    let mut arena = arena(131, &[]);
    let view = arena.root();
    for slot in 0..131 {
        set_body(&mut arena, slot, [slot as f64 * 20.0, 0.0, 10.0, 10.0]);
    }
    arena.view_mut(view).cell_size = 10.0;
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == 3).then_some(CancelReason::Cancelled)
    };
    let poll = ScoringPoll::deferred(Cancellation::Poll(&cancel));
    let request = Evaluation {
        arena: &arena,
        abductions: None,
        poll: &poll,
    };
    let neighbors = (1..131).collect::<Vec<_>>();
    let mut matched = vec![false; 130];
    assert!(
        matches!(request.pair_score(0,view,&neighbors,&mut matched),Err(error)
        if error.kind == WorkErrorKind::Cancelled(CancelReason::Cancelled))
    );
    assert_eq!(polls.get(), 3);
    assert!(matched.iter().all(|matched| !matched));
}

fn wide_fixture() -> (GraphArena, Vec<SourceEdgeAbduction>) {
    let mut edges = Vec::new();
    let mut bodies = vec![[1000.0, 1000.0, 40.0, 40.0]];
    let mut previous = None;
    for index in 0..20 {
        for sign in [-1.0, 1.0] {
            let slot = bodies.len();
            let offset = f64::from(100 + 40 * (index % 5));
            let lane = f64::from(index / 5) * 50.0;
            let [x, y] = if index % 2 == 0 {
                [1005.0 + sign * offset, 1005.0 + lane]
            } else {
                [1005.0 + lane, 1005.0 + sign * offset]
            };
            bodies.push([x, y, 30.0, 30.0]);
            edges.push([0, slot]);
            if index % 7 == 0 {
                edges.push([slot, 0]);
            }
            if let Some(previous) = previous
                && index % 3 == 0
            {
                edges.push([previous, slot]);
            }
            previous = Some(slot);
        }
    }
    let container = bodies.len();
    bodies.push([1500.0, 1500.0, 300.0, 300.0]);
    let mut abductions = Vec::new();
    for index in 0..3 {
        let child = bodies.len();
        bodies.push([1550.0 + index as f64 * 60.0, 1550.0, 30.0, 30.0]);
        for external in [0, index + 2] {
            abductions.push(SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge: edges.len(),
                original_from: Some(child),
                original_to: None,
                current_from: Some(container),
                current_to: Some(external),
            });
            edges.push([child, external]);
        }
    }
    edges.push([container, 0]);
    let mut arena = arena(bodies.len(), &edges);
    let view = arena.root();
    for (slot, body) in bodies.into_iter().enumerate() {
        set_body(&mut arena, slot, body);
    }
    arena.node_state[container].is_container = true;
    let children = (container + 1..arena.node_state.len()).collect::<Vec<_>>();
    for &child in &children {
        arena.ordered_graph.nodes[child].parent = Some(container);
    }
    arena
        .containers_mut(view)
        .get_mut(&None)
        .unwrap()
        .retain(|slot| *slot <= container);
    arena.containers_mut(view).insert(Some(container), children);
    arena.compute_cell_size(view);
    (arena, abductions)
}

#[test]
fn source_wide_symmetry_matches_linear_membership_and_uncached_recursion() {
    let (arena, abductions) = wide_fixture();
    let nodes = &arena.view(arena.root()).nodes;
    let mut saw_symmetry = false;
    for abductions in [None, Some(&abductions[..])] {
        let run = |threshold, cache| {
            let poll = ScoringPoll::new(Cancellation::Signal(&|| None)).unwrap();
            let mut workspace = SourceSymmetryWorkspace::new(cache);
            workspace.set_threshold = threshold;
            let mut values = Vec::new();
            for &node in nodes {
                for check_neighbors in [true, false] {
                    values.push(
                        arena
                            .source_node_symmetry_polled(
                                node,
                                abductions,
                                check_neighbors,
                                &poll,
                                &mut workspace,
                            )
                            .unwrap()
                            .to_bits(),
                    );
                }
            }
            if cache {
                assert!(!workspace.buffers.memo.is_empty());
            }
            values
        };
        let expected = run(usize::MAX, false);
        saw_symmetry |= expected.iter().any(|&value| value != 0);
        for threshold in [0, 1, 4, 32] {
            assert_eq!(run(threshold, false), expected);
            assert_eq!(run(threshold, true), expected);
        }
        let total: f64 = expected
            .iter()
            .step_by(2)
            .copied()
            .map(f64::from_bits)
            .sum();
        assert_eq!(
            arena
                .source_nodes_symmetry(nodes, abductions, Cancellation::None)
                .unwrap()
                .to_bits(),
            total.to_bits()
        );
    }
    assert!(saw_symmetry);
}

#[test]
fn source_scoring_pool_bounds_the_complete_symmetry_workspace() {
    drop(SYMMETRY_SCRATCH.with(Cell::take));
    let mut large = SourceSymmetryWorkspace::new(false);
    for _ in 0..5 {
        let mut frame = Frame::default();
        frame.clear(MAX_RETAINED_ENTRIES);
        frame.children.reserve_exact(MAX_RETAINED_ENTRIES);
        large.buffers.frames.push(frame);
    }
    drop(large);
    assert!(SYMMETRY_SCRATCH.with(Cell::take).is_none());
    for _ in 0..4 {
        let next = SourceSymmetryWorkspace::new(false);
        assert!(next.buffers.frames.is_empty());
    }
    println!("TALA_SOURCE_SCORING_POOL oversized symmetry workspace: dropped");

    let mut small = SourceSymmetryWorkspace::new(true);
    let mut frame = Frame::default();
    frame.clear(8);
    let backing = frame.used.as_ptr();
    small.buffers.frames.push(frame);
    small.buffers.memo.insert(11, 12.0);
    drop(small);
    let retained = SourceSymmetryWorkspace::new(false);
    assert_eq!(retained.buffers.frames[0].used.as_ptr(), backing);
    assert!(retained.buffers.frames[0].used.is_empty());
    assert!(retained.buffers.memo.is_empty());
    assert!(!retained.memo_neighbors);
    println!("TALA_SOURCE_SCORING_POOL small symmetry workspace: retained");
}
