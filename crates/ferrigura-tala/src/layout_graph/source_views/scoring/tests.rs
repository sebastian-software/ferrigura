// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{graph,state_hash_test}.go.

use std::cell::Cell;

use crate::limits::{CancelReason, WorkErrorKind};

use super::super::tests::arena;
use super::*;

#[derive(serde::Deserialize)]
struct Oracle {
    state: Vec<String>,
    geometry: Vec<(usize, i64, usize, String, String, String, String)>,
}

fn oracle() -> Oracle {
    serde_json::from_str(if cfg!(target_arch = "aarch64") {
        include_str!("testdata/arm64.json")
    } else {
        include_str!("testdata/amd64.json")
    })
    .unwrap()
}

#[test]
fn source_view_edge_length_state_matches_the_original_graph_hash_fixture() {
    let mut pairs = Vec::new();
    for node in 1..=150 {
        if node > 1 {
            pairs.push([node - 1, node]);
        }
        if node > 17 && node % 4 == 2 {
            pairs.push([node, node - 17]);
        }
    }
    pairs.push([0, 1]);
    let mut graph = arena(151, &pairs);
    let root = graph.root();
    for edge in &mut graph.ordered_graph.edges {
        // Go Graph.Connect does not assign an EntityID.
        edge.id = 0;
    }
    for (index, body) in graph.ordered_graph.nodes.iter_mut().enumerate() {
        let [x, y, width, height] = if index == 0 {
            body.id = 1000;
            [-600.0, -500.0, 400.0, 300.0]
        } else {
            let i = i32::try_from(index - 1).unwrap();
            body.id = i64::from(i + 1);
            let (x, y) = if i % 25 == 3 {
                (-580 + i % 5 * 40, -480 + i % 3 * 30)
            } else {
                (i % 15 * 60, i / 15 * 45 + i % 4 * 3)
            };
            [x, y, 20 + i % 7, 10 + i % 3].map(f64::from)
        };
        body.width = width;
        body.height = height;
        graph.node_state[index].top_left = Some(Point { x, y });
    }
    graph.compute_cell_size(root);
    graph.node_state[3].top_left = Some(Point {
        x: 0.0,
        y: f64::INFINITY,
    });
    graph.ordered_graph.nodes[4].width = f64::from_bits(0x7ff8_0000_0000_0001);
    graph.ordered_graph.nodes[5].id = -7;
    let moves = [
        SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 0,
            original_from: Some(1),
            original_to: None,
            current_from: None,
            current_to: Some(2),
        },
        SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 1,
            original_from: Some(6),
            original_to: Some(3),
            current_from: Some(4),
            current_to: Some(5),
        },
    ];
    let mut state = Vec::new();
    for costs in [
        super::super::RoutingCosts::default(),
        super::super::RoutingCosts {
            turn: 1.5,
            non_center_port: 0.25,
            crossing: 7.0,
        },
    ] {
        *graph.view_mut(root).routing_costs_mut() = costs;
        for flags in 0..8 {
            for abductions in [None, Some(moves.as_slice())] {
                let options = SourceEdgeLengthOptions {
                    abductions,
                    include_node_sizes: flags & 1 != 0,
                    enforce_minimum_gap: flags & 2 != 0,
                    penalize_direction: flags & 4 != 0,
                };
                state.push(format!(
                    "{:016x}",
                    graph.source_edge_length_state(root, options)
                ));
            }
        }
    }
    graph.node_state[7].top_left = None;
    *graph.view_mut(root).routing_costs_mut() = super::super::RoutingCosts::default();
    state.push(format!(
        "{:016x}",
        graph.source_edge_length_state(root, SourceEdgeLengthOptions::default())
    ));
    assert_eq!(state, oracle().state);
}

fn scoring_graph(case: usize) -> GraphArena {
    let mut graph = arena(8, &[[0, 1], [2, 3], [4, 5], [6, 7], [1, 5], [0, 3], [5, 7]]);
    let root = graph.root();
    for (index, [x, y, width, height]) in [
        [-38.125, -10.67, 29.33, 20.188],
        [173.993, 95.984, 21.925, 58.1],
        [-2.643, 135.42, 34.21, 17.843],
        [154.95, -31.13, 47.364, 54.632],
        [-26.93, 6.37, 10.7, 18.5],
        [169.929, 187.27, 25.63, 18.613],
        [16.734, 210.512, 10.171, 17.814],
        [270.47, 84.168, 11.264, 45.615],
    ]
    .into_iter()
    .enumerate()
    {
        let node = &mut graph.ordered_graph.nodes[index];
        node.width = width;
        node.height = height;
        node.parent = match index {
            4 | 5 => Some(0),
            6 | 7 => Some(2),
            _ => None,
        };
        graph.node_state[index].is_container = index == 0 || index == 2;
        graph.node_state[index].top_left = Some(Point { x, y });
    }
    graph.compute_cell_size(root);
    match case {
        0 => {}
        1 => graph.node_state[3].top_left = None,
        2 => graph.view_mut(root).edges.truncate(2),
        3 => {
            graph.view_mut(root).nodes.truncate(1);
            graph.view_mut(root).edges.clear();
        }
        4 => graph = arena(0, &[]),
        5 => {
            graph.node_state[5].top_left = Some(Point {
                x: 6789.321,
                y: -4042.382,
            })
        }
        6 => {
            graph.ordered_graph.nodes[0].incident_edges = vec![6];
            graph.view_mut(root).nodes.truncate(1);
        }
        _ => panic!("unknown fixture {case}"),
    }
    graph
}

#[test]
fn source_view_crossings_and_cached_routing_costs_match_pinned_go() {
    for (case, crossings, checkpoints, turn, cost, cached_turn, cached_cost) in oracle().geometry {
        let mut graph = scoring_graph(case);
        let root = graph.root();
        let calls = Cell::new(0);
        assert_eq!(
            graph
                .source_graph_edge_crossings(
                    root,
                    Cancellation::Poll(&|| {
                        calls.set(calls.get() + 1);
                        None
                    })
                )
                .unwrap(),
            crossings,
            "fixture {case}"
        );
        assert_eq!(calls.get(), checkpoints, "fixture {case}");
        for stop in 1..=checkpoints {
            calls.set(0);
            let err = graph
                .source_graph_edge_crossings(
                    root,
                    Cancellation::Poll(&|| {
                        calls.set(calls.get() + 1);
                        (calls.get() >= stop).then_some(CancelReason::Cancelled)
                    }),
                )
                .unwrap_err();
            assert_eq!(err.kind, WorkErrorKind::Cancelled(CancelReason::Cancelled));
            assert_eq!(calls.get(), stop);
        }
        assert_eq!(
            graph
                .source_graph_edge_crossings(root, Cancellation::None)
                .unwrap(),
            crossings
        );
        assert_eq!(
            format!("{:016x}", graph.source_turn_cost(root).to_bits()),
            turn,
            "fixture {case}"
        );
        assert_eq!(
            format!("{:016x}", graph.source_crossing_cost(root).to_bits()),
            cost,
            "fixture {case}"
        );
        if let Some(state) = graph.node_state.first_mut() {
            state.top_left.as_mut().unwrap().x -= 12_450.0;
        }
        assert_eq!(
            format!("{:016x}", graph.source_turn_cost(root).to_bits()),
            cached_turn,
            "fixture {case}"
        );
        assert_eq!(
            format!("{:016x}", graph.source_crossing_cost(root).to_bits()),
            cached_cost,
            "fixture {case}"
        );
    }
}

#[test]
fn positioned_options_match_the_source_swap_and_transpose_defaults() {
    assert_eq!(SourceEdgeLengthOptions::POSITIONED.flags(), 5);
    assert!(SourceEdgeLengthOptions::POSITIONED.abductions.is_none());
}

#[test]
fn source_endpoint_captions_follow_go_utf8_byte_threshold_through_cloning() {
    use super::super::EdgeEndpointLabels;
    type Row = (usize, usize, String, bool);
    let rows: Vec<Row> = serde_json::from_str(include_str!("testdata/terminal-text.json")).unwrap();
    for (case, endpoint, text, expected) in rows {
        let mut graph = arena(2, &[[0, 1]]);
        let root = graph.root();
        let mut texts = [None; 2];
        texts[endpoint] = Some(text.as_str());
        let labels = EdgeEndpointLabels::from_authored([Some([23.0, 7.0]); 2], None, texts);
        graph.edge_endpoint_labels.insert(0, labels);
        assert_eq!(labels.has_large_caption(), expected, "{case}:{endpoint}");
        let cloned = graph
            .clone_source_view(root, Some(Cancellation::None))
            .unwrap();
        assert_eq!(
            cloned.edge_endpoint_labels[&0].has_large_caption(),
            expected,
            "{case}:{endpoint}"
        );
    }
    assert!(
        !EdgeEndpointLabels::from_authored([Some([150.0, 75.0]); 2], None, [None; 2])
            .has_large_caption()
    );
}

#[test]
fn source_positioned_graph_edge_cost_matches_go_cold_cached_and_signal() {
    use super::positioned::tests::positioned_input;
    type Row = (usize, String, String, String, usize, usize, usize);
    let oracle: Vec<Row> = serde_json::from_str(if cfg!(target_arch = "aarch64") {
        include_str!("testdata/graph-arm64.json")
    } else {
        include_str!("testdata/graph-amd64.json")
    })
    .unwrap();
    let mut mismatches = Vec::new();
    for (case, expected, turn, crossing, cold, next, warm) in oracle {
        let (arena, options) = positioned_input(case);
        let root = arena.root();
        let key = arena.source_edge_length_state(root, options);
        let expected = u64::from_str_radix(&expected, 16).unwrap();
        let calls = Cell::new(0);
        let track = || {
            calls.set(calls.get() + 1);
            None
        };
        for (label, checks) in [("cold", cold), ("next", next), ("warm", warm)] {
            calls.set(0);
            let actual = arena
                .source_edge_length(root, options, Cancellation::Poll(&track))
                .unwrap();
            if (actual.to_bits(), calls.get()) != (expected, checks) {
                mismatches.push(format!(
                    "graph {case} {label}: ({:016x}, {}), expected ({expected:016x}, {checks})",
                    actual.to_bits(),
                    calls.get()
                ));
            }
        }
        let costs = arena.view(root).routing_costs();
        assert_eq!(format!("{:016x}", costs.turn.to_bits()), turn, "{case}");
        assert_eq!(
            format!("{:016x}", costs.crossing.to_bits()),
            crossing,
            "{case}"
        );
        if key != 0 {
            assert_eq!(
                arena
                    .view(root)
                    .edge_length_cache
                    .get(&key)
                    .unwrap()
                    .to_bits(),
                expected,
                "{case}"
            );
        }
        let (arena, options) = positioned_input(case);
        let value = arena
            .source_edge_length(root, options, Cancellation::Signal(&|| None))
            .unwrap();
        assert_eq!(value.to_bits(), expected, "{case} signal");
        for stop in [1, cold / 2, cold - 1, cold] {
            let (arena, options) = positioned_input(case);
            calls.set(0);
            let cancel = || {
                calls.set(calls.get() + 1);
                (calls.get() == stop).then_some(CancelReason::Cancelled)
            };
            let error = arena
                .source_edge_length(root, options, Cancellation::Poll(&cancel))
                .unwrap_err();
            assert_eq!(
                error.kind,
                WorkErrorKind::Cancelled(CancelReason::Cancelled)
            );
            assert_eq!(calls.get(), stop);
            assert!(arena.view(root).edge_length_cache.is_empty());
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

// D2 b463ea5, internal/layoutgraph/geometry_policy_test.go.
#[test]
fn source_placement_cost_weights_retain_the_original_float_bits() {
    assert_eq!(
        [
            TURN_PENALTY_MULTIPLIER.to_bits(),
            CENTER_PORT_MULTIPLIER.to_bits(),
            CROSSING_COST_WEIGHT.to_bits(),
        ],
        [
            0x3fc0_0000_0000_0000,
            0x3fa5_f3b6_45a1_cabf,
            0x3fbc_4fc1_df33_00de,
        ]
    );
}
