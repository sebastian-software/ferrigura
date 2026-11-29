// SPDX-License-Identifier: MPL-2.0
// Source cases: D2 b463ea5, internal/placementcost/{edge_length_fanout,symmetry_frames}_test.go.

use super::super::{GraphArena, SourceEdgeAbduction};
use super::{Cancellation, SourceEdgeLengthOptions, arena};
use crate::Point;
use crate::layout_graph::Label;
use crate::limits::scoring::edge_length_helper_count;

#[derive(Clone, Copy)]
struct Body {
    origin: [i32; 2],
    size: [i32; 2],
    parent: Option<usize>,
    container: bool,
}

impl Body {
    fn leaf(origin: [i32; 2], size: [i32; 2], parent: Option<usize>) -> Self {
        Self {
            origin,
            size,
            parent,
            container: false,
        }
    }

    fn frame(origin: [i32; 2], size: [i32; 2]) -> Self {
        Self {
            origin,
            size,
            parent: None,
            container: true,
        }
    }
}

fn positioned_fixture(bodies: &[Body], pairs: &[[usize; 2]]) -> GraphArena {
    let mut graph = arena(bodies.len(), pairs);
    let root = graph.root();
    graph.containers_mut(root).clear();
    for (slot, body) in bodies.iter().enumerate() {
        let [x, y] = body.origin.map(f64::from);
        let [width, height] = body.size.map(f64::from);
        graph.node_state[slot].top_left = Some(Point { x, y });
        graph.node_state[slot].is_container = body.container;
        graph.node_state[slot].source_shape_is_unset = true;
        graph.ordered_graph.nodes[slot].width = width;
        graph.ordered_graph.nodes[slot].height = height;
        graph.ordered_graph.nodes[slot].parent = body.parent;
        if let Some(parent) = body.parent {
            graph.ordered_graph.nodes[parent].children.push(slot);
        }
        graph
            .containers_mut(root)
            .entry(body.parent)
            .or_default()
            .push(slot);
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.id = 0;
        edge.target_arrow = false;
    }
    graph.compute_cell_size(root);
    graph
}

fn wide_symmetry_fixture() -> GraphArena {
    let mut bodies = vec![Body::leaf([1000, 1000], [40, 40], None)];
    let mut edges = Vec::new();
    let mut previous = None;
    for index in 0..20 {
        for side in [-1, 1] {
            let offset = 100 + 40 * (index % 5);
            let across = 1005 + side * offset;
            let along = 1005 + index / 5 * 50;
            let origin = if index % 2 == 0 {
                [across, along]
            } else {
                [along, across]
            };
            let slot = bodies.len();
            bodies.push(Body::leaf(origin, [30, 30], None));
            edges.push([0, slot]);
            if index % 7 == 0 {
                edges.push([slot, 0]);
            }
            if let Some(last) = previous
                && index % 3 == 0
            {
                edges.push([last, slot]);
            }
            previous = Some(slot);
        }
    }
    let frame = bodies.len();
    bodies.push(Body::frame([1500, 1500], [300, 300]));
    for child in 0..3 {
        let slot = bodies.len();
        let offset = i32::try_from(child).unwrap();
        bodies.push(Body::leaf(
            [1550 + offset * 60, 1550],
            [30, 30],
            Some(frame),
        ));
        edges.extend([[slot, 0], [slot, 2 + child]]);
    }
    edges.push([frame, 0]);
    positioned_fixture(&bodies, &edges)
}

fn large_edge_length_fixture() -> GraphArena {
    let mut bodies = vec![Body::frame([-600, -500], [400, 300])];
    let mut edges = Vec::new();
    let mut labeled = Vec::new();
    for index in 0i32..150 {
        let slot = bodies.len();
        let parent = (index % 25 == 3).then_some(0);
        let origin = if parent.is_some() {
            [-580 + index % 5 * 40, -480 + index % 3 * 30]
        } else {
            [index % 15 * 60, index / 15 * 45 + index % 4 * 3]
        };
        bodies.push(Body::leaf(origin, [20 + index % 7, 10 + index % 3], parent));
        if index > 0 {
            if index % 9 == 0 {
                labeled.push(edges.len());
            }
            edges.push([slot - 1, slot]);
        }
        if index >= 17 && index % 4 == 1 {
            edges.push([slot, slot - 17]);
        }
    }
    edges.push([0, 1]);
    let mut graph = positioned_fixture(&bodies, &edges);
    for (slot, node) in graph.ordered_graph.nodes.iter_mut().enumerate() {
        node.id = if slot == 0 {
            1000
        } else {
            i64::try_from(slot).unwrap()
        };
    }
    for slot in labeled {
        graph.ordered_graph.edges[slot].label = Some(Label {
            text: "label".into(),
            width: 20.0,
            height: 8.0,
        });
    }
    graph
}

#[test]
fn source_edge_length_symmetry_memo_matches_unmemoized_with_and_without_workers() {
    let fixtures = [
        (
            wide_symmetry_fixture(),
            [0x4147_c7ae_0614_67ef, 0x4147_c783_e075_d3a6],
        ),
        (large_edge_length_fixture(), [0x4161_2dce_9ac4_1da5; 2]),
    ];
    for (mut graph, expected) in fixtures {
        let root = graph.root();
        let nodes = graph.view(root).nodes.len();
        let edges = graph.view(root).edges.len();
        let abductions: Vec<_> = graph
            .view(root)
            .edges
            .iter()
            .filter_map(|&slot| {
                let edge = &graph.ordered_graph.edges[slot];
                let parent = graph.ordered_graph.nodes[edge.from].parent?;
                Some(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: slot,
                    original_from: Some(edge.from),
                    original_to: None,
                    current_from: Some(parent),
                    current_to: Some(edge.to),
                })
            })
            .collect();
        let active = || None;
        for (abductions, expected) in [None, Some(abductions.as_slice())]
            .into_iter()
            .zip(expected)
        {
            let options = SourceEdgeLengthOptions {
                abductions,
                ..SourceEdgeLengthOptions::POSITIONED
            };
            for processors in [1, 8] {
                graph.view_mut(root).reset_placement_costs();
                let unmemoized = graph
                    .source_edge_length_with_processors(
                        root,
                        options,
                        Cancellation::None,
                        processors,
                    )
                    .unwrap();
                graph.view_mut(root).reset_placement_costs();
                let memoized = graph
                    .source_edge_length_with_processors(
                        root,
                        options,
                        Cancellation::Signal(&active),
                        processors,
                    )
                    .unwrap();
                assert_eq!(unmemoized.to_bits(), expected);
                assert_eq!(memoized.to_bits(), expected);
                println!(
                    "TALA_SOURCE_EDGE_LENGTH_MEMO {}",
                    serde_json::json!([
                        nodes,
                        edges,
                        abductions.unwrap_or_default().len(),
                        processors,
                        edge_length_helper_count(nodes, edges, processors),
                        format!("{:016x}", unmemoized.to_bits()),
                        format!("{:016x}", memoized.to_bits()),
                    ])
                );
            }
        }
    }
}

#[test]
fn source_edge_length_shared_evaluation_matches_inline_in_all_modes() {
    let mut graph = large_edge_length_fixture();
    let root = graph.root();
    let nodes = graph.view(root).nodes.len();
    let edges = graph.view(root).edges.len();
    assert_eq!(edge_length_helper_count(nodes, edges, 8), 3);
    let options = [
        SourceEdgeLengthOptions::POSITIONED,
        SourceEdgeLengthOptions::SIZELESS,
        SourceEdgeLengthOptions {
            abductions: Some(&[]),
            penalize_direction: false,
            ..SourceEdgeLengthOptions::POSITIONED
        },
    ];
    for (mode, options) in options.into_iter().enumerate() {
        graph.view_mut(root).reset_placement_costs();
        let inline = graph
            .source_edge_length_with_processors(root, options, Cancellation::None, 1)
            .unwrap();
        for trial in 0..20 {
            graph.view_mut(root).reset_placement_costs();
            let shared = graph
                .source_edge_length_with_processors(root, options, Cancellation::None, 8)
                .unwrap();
            assert_eq!(shared.to_bits(), inline.to_bits());
            println!(
                "TALA_SOURCE_EDGE_LENGTH_SHARED {}",
                serde_json::json!([
                    mode,
                    trial,
                    format!("{:016x}", inline.to_bits()),
                    format!("{:016x}", shared.to_bits()),
                ])
            );
        }
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn source_edge_length_worker_signal_is_sampled_on_its_origin_only() {
    use std::cell::Cell;
    use std::thread;

    use crate::limits::{CancelReason, WorkErrorKind};

    let graph = large_edge_length_fixture();
    let root = graph.root();
    let thread = thread::current().id();
    let polls = Cell::new(0);
    let signal = || {
        assert_eq!(thread::current().id(), thread);
        polls.set(polls.get() + 1);
        (polls.get() == 5).then_some(CancelReason::DeadlineExceeded)
    };
    let options = SourceEdgeLengthOptions::POSITIONED;
    let rejected = graph
        .source_edge_length_with_processors(root, options, Cancellation::Signal(&signal), 8)
        .unwrap_err();
    assert_eq!(
        rejected.kind,
        WorkErrorKind::Cancelled(CancelReason::DeadlineExceeded)
    );
    assert!(graph.view(root).edge_length_cache.is_empty());
    let recovered = graph
        .source_edge_length_with_processors(root, options, Cancellation::None, 8)
        .unwrap();
    assert_eq!(recovered.to_bits(), 0x4161_2dce_9ac4_1da5);
}
