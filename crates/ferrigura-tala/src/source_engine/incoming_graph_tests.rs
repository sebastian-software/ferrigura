// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline_correctness_test.go and layout testdata.

use std::collections::HashSet;

use super::{SourceStartup, pipeline::Stage};
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::limits::Cancellation;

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
    let source = include_bytes!("incoming_graph_tests/simple_container_hierarchy.json");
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
