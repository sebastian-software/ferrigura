// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/{cancellation,pipeline_correctness,sequence_integration}_test.go
// and layout testdata.

use std::{cell::Cell, collections::HashSet};

use super::{SourceStartup, pipeline::Stage, transaction_work};
use crate::Error;
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::limits::{CancelReason, Cancellation};

mod combined_entities;
mod packing;

const SEED: i64 = 123;

fn decode(source: &[u8]) -> GraphArena {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(source, Some(&mut arena), Some(Cancellation::None)).unwrap();
    arena
}

fn completed(arena: &GraphArena, observe_routing: bool) -> GraphArena {
    SourceStartup::run_seed(arena, SEED, None, Cancellation::None, observe_routing)
        .unwrap()
        .arena
}

fn encoded(arena: &GraphArena) -> Vec<u8> {
    GraphArena::marshal_source_graph(Some((arena, arena.root())), Some(Cancellation::None)).unwrap()
}

#[test]
fn fresh_source_layout_ignores_stale_routes_before_bin_pack() {
    let source = include_bytes!("incoming_graph_tests/larger_tree.json");
    let with_routes = decode(source);
    let mut without_routes = decode(source);
    assert!(!with_routes.edge_routes.is_empty());
    without_routes.edge_routes.clear();

    assert_eq!(
        encoded(&completed(&with_routes, false)),
        encoded(&completed(&without_routes, false)),
    );
}

#[test]
fn source_layout_preserves_an_empty_container() {
    let arena = decode(include_bytes!("incoming_graph_tests/empty_container.json"));
    let empty_id = arena.ordered_graph.nodes[0].id;
    for observe_routing in [false, true] {
        let output = completed(&arena, observe_routing);
        let slot = output
            .ordered_graph
            .nodes
            .iter()
            .position(|node| node.id == empty_id)
            .unwrap();
        assert!(output.node_state[slot].is_container);
        assert!(output.containers(output.root())[&Some(slot)].is_empty());
    }
}

#[test]
fn source_hierarchy_membership_is_consistent_after_preprocess_and_clone() {
    let source =
        include_bytes!("../layout_graph/source_hierarchy/testdata/simple-container-input.json");
    let mut workspace = SourceStartup::new(decode(source), SEED);
    workspace.run_through(Stage::PreprocessHierarchies).unwrap();
    let arena = workspace.arena;
    let copy = arena
        .clone_source_view(arena.root(), Some(Cancellation::None))
        .unwrap();
    for graph in [&arena, &copy] {
        let mut members = 0;
        for &slot in &graph.view(graph.root()).nodes {
            if let Some(hierarchy) = graph.node_state[slot].hierarchy {
                members += 1;
                let levels = &graph.hierarchy_records[hierarchy.0].levels;
                assert!(levels.contains_key(&slot));
                for &member in levels.keys() {
                    assert_eq!(graph.node_state[member].hierarchy, Some(hierarchy));
                }
            }
        }
        assert!(members > 0);
    }
}

#[test]
fn source_layout_can_run_twice_without_vessel_identity_collisions() {
    let source = include_bytes!("incoming_graph_tests/large_nested.json");
    let render_twice = |observe_routing| {
        let mut arena = decode(source);
        for iteration in 1..=2 {
            arena =
                SourceStartup::run_seed(&arena, SEED, None, Cancellation::None, observe_routing)
                    .unwrap_or_else(|error| panic!("layout {iteration}: {error:?}"))
                    .arena;
            let root = arena.root();
            for &slot in &arena.view(root).nodes {
                assert!(!arena.node_state[slot].is_cluster_vessel);
            }
            let sequence_ids: HashSet<_> = arena
                .sequences(root)
                .keys()
                .map(|&slot| arena.ordered_graph.nodes[slot].id)
                .collect();
            for &slot in arena.clusters(root).keys() {
                assert!(!sequence_ids.contains(&arena.ordered_graph.nodes[slot].id));
            }
        }
        encoded(&arena)
    };
    assert_eq!(render_twice(false), render_twice(true));
}

#[test]
fn source_preprocess_sequence_normalizes_raw_step_sizes() {
    use crate::{go_rand::GoRand, layout_graph::source_sequences::add_sequences};

    let mut arena = decode(
        br#"{
          "nodes": [
            {"id":1,"width":20,"height":10,"shapeType":"Step"},
            {"id":2,"width":40,"height":30,"shapeType":"Step"}
          ],
          "edges":[{"id":-1,"originalId":0,"from":1,"to":2}],
          "containers":{"0":[1,2]}
        }"#,
    );
    let root = arena.root();
    add_sequences(&mut arena, root, &mut GoRand::new(1), Cancellation::None).unwrap();

    let nodes = &arena.ordered_graph.nodes;
    assert_eq!((nodes[0].width, nodes[0].height), (70.0, 30.0));
    assert_eq!((nodes[1].width, nodes[1].height), (40.0, 30.0));
}

#[test]
fn source_sequence_layout_round_trips_through_graph_json() {
    let source = decode(
        br#"{
          "nodes": [
            {"id":1,"width":100,"height":100,"shapeType":"Step"},
            {"id":2,"width":100,"height":100,"shapeType":"Step"},
            {"id":3,"width":100,"height":100,"shapeType":"Circle"}
          ],
          "edges":[{"id":-1,"originalId":0,"from":1,"to":3}],
          "containers":{"0":[1,2,3]}
        }"#,
    );
    let mut workspace = SourceStartup::new(source, 1);
    workspace.run_through(Stage::Normalize).unwrap();

    let first = encoded(&workspace.arena);
    assert_eq!(encoded(&decode(&first)), first);
}

#[test]
fn source_sequence_layout_can_run_twice_with_the_same_output() {
    let arena = decode(include_bytes!("incoming_graph_tests/sequence.json"));
    let first = completed(&arena, false);
    assert!(!first.sequences(first.root()).is_empty());
    let second = completed(&first, false);

    assert_eq!(encoded(&second), encoded(&first));
}

#[test]
fn source_autolayout_rejects_cancellation_before_work() {
    let input = decode(b"{}");
    let checks = Cell::new(0);
    let poll = || {
        checks.set(checks.get() + 1);
        Some(CancelReason::Cancelled)
    };

    let result = SourceStartup::run_seed(&input, 1, None, Cancellation::Poll(&poll), false);
    assert_eq!(result.err(), Some(Error::Cancelled));
    assert_eq!(checks.get(), 1);
}

#[test]
fn source_layout_cancels_before_committing_an_empty_graph() {
    let input = decode(b"{}");
    let before = encoded(&input);
    let checking = Cell::new(0);
    let count = || {
        checking.set(checking.get() + 1);
        None
    };
    let _ = transaction_work(Cancellation::Poll(&count)).unwrap();
    input
        .clone_source_view(input.root(), Some(Cancellation::Poll(&count)))
        .unwrap();
    let last = checking.get() + 1;

    checking.set(0);
    let cancel_at_commit = || {
        checking.set(checking.get() + 1);
        (checking.get() >= last).then_some(CancelReason::Cancelled)
    };
    let result = SourceStartup::run_seed(
        &input,
        1,
        None,
        Cancellation::Poll(&cancel_at_commit),
        false,
    );

    assert_eq!(result.err(), Some(Error::Cancelled));
    assert_eq!(checking.get(), last);
    assert_eq!(encoded(&input), before);
}

#[test]
fn source_layout_cancels_after_invalidation_without_mutating_the_input() {
    let input = decode(
        br#"{
          "nodes": [
            {"id":1,"width":40,"height":40,"topLeft":{"x":0,"y":0},"fixedTopLeft":{"x":0,"y":0}},
            {"id":2,"width":40,"height":40,"topLeft":{"x":200,"y":0},"fixedTopLeft":{"x":200,"y":0}}
          ],
          "edges":[{"id":-1,"originalId":0,"from":1,"to":2,"points":[{"x":40,"y":20},{"x":200,"y":20}]}],
          "containers":{"0":[1,2]}
        }"#,
    );
    let before = encoded(&input);
    let layout_started = Cell::new(false);
    let checks = Cell::new(0);
    let poll = || {
        if layout_started.get() {
            checks.set(checks.get() + 1);
        }
        // The first check enters the pipeline. The next two bracket Prescale,
        // after its incoming route state has been reset.
        (checks.get() >= 4).then_some(CancelReason::Cancelled)
    };
    let result = SourceStartup::run_seed_with_setup(
        &input,
        1,
        None,
        Cancellation::Poll(&poll),
        false,
        |workspace| {
            assert_eq!(workspace.arena.edge_routes[&0].len(), 2);
            layout_started.set(true);
            Ok(())
        },
    );

    assert_eq!(result.err(), Some(Error::Cancelled));
    assert_eq!(checks.get(), 4);
    assert_eq!(encoded(&input), before);
}

#[test]
fn source_optimization_stages_reject_cancellation_before_work() {
    use super::pipeline::Workspace;

    let cancelled = Cell::new(false);
    let poll = || cancelled.get().then_some(CancelReason::Cancelled);
    let stages = [
        Stage::GapNormalization,
        Stage::OptimizeClusters,
        Stage::BalanceSymmetry,
        Stage::SwapStuff,
        Stage::Transpose,
        Stage::Dejitter,
        Stage::Equidistance,
    ];
    for stage in stages {
        cancelled.set(false);
        let mut work = transaction_work(Cancellation::Signal(&poll)).unwrap();
        let mut workspace = SourceStartup::new(decode(b"{}"), 1);
        cancelled.set(true);

        assert_eq!(
            workspace.run_stage(stage, &mut work),
            Err(Error::Cancelled),
            "{stage:?}",
        );
    }
}
