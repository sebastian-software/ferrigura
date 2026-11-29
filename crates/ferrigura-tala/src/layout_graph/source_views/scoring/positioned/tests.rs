// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length.go.

use std::cell::Cell;

use super::super::super::{EdgeEndpointLabels, tests::arena};
use super::super::sizeless::tests::sized_input;
use super::*;
use crate::layout_graph::{Direction, Label};
use crate::limits::{CancelReason, WorkErrorKind};
use crate::node_shape::D2ShapeKind;

pub(in crate::layout_graph::source_views::scoring) fn positioned_input(
    case: usize,
) -> (GraphArena, SourceEdgeLengthOptions<'static>) {
    if case < 12 {
        let (mut graph, mut opts) = sized_input(case);
        opts.include_node_sizes = true;
        opts.enforce_minimum_gap = case % 3 == 2;
        let root = graph.root();
        graph.node_state[1].is_container = true;
        graph
            .containers_mut(root)
            .get_mut(&None)
            .unwrap()
            .retain(|&node| node != 2);
        graph.containers_mut(root).insert(Some(1), vec![2]);
        if case == 6 {
            let cluster = graph.clusters(root)[&0];
            graph.cluster_records[cluster.0].nodes = vec![8].into();
            graph.node_state[8].cluster = Some(cluster);
        }
        if case == 7 {
            let cluster = graph.clusters(root)[&0];
            graph.cluster_records[cluster.0].nodes = vec![2].into();
        }
        return (graph, opts);
    }
    let [x, y] = [
        [185.3, 6.3],
        [-181.22, 8.75],
        [190.0, 170.0],
        [-180.2, 167.3],
        [-170.9, -156.0],
        [178.0, -167.1],
        [9.3, 163.87],
        [-7.43, -201.2],
        [183.7, 52.35],
        [-6.7, 135.51],
    ][case - 12];
    let mut edges = vec![[0, 1]];
    if case == 21 {
        edges.extend([[1, 0], [0, 1], [0, 2]]);
    }
    if case >= 21 {
        edges.push([2, 1]);
    }
    let mut graph = arena(7, &edges);
    let root = graph.root();
    for (slot, [x, y, width, height]) in [
        [5.3, -4.25, 73.6, 75.5],
        [x, y, 78.73, 59.3],
        [40.0, 52.0, 31.5, 28.7],
        [106.0, 33.25, 30.4, 39.3],
        [-20.0, 87.2, 39.2, 20.1],
        [118.0, 118.0, 20.0, 20.0],
        [92.0, -37.0, 50.5, 65.125],
    ]
    .into_iter()
    .enumerate()
    {
        let body = &mut graph.ordered_graph.nodes[slot];
        body.width = width;
        body.height = height;
        graph.node_state[slot].top_left = Some(Point { x, y });
        if case == 17 && matches!(slot, 4 | 5) {
            body.parent = Some(3);
        }
        if case == 17 && slot == 3 || case == 18 && slot < 2 {
            graph.node_state[slot].is_container = true;
        }
        if case >= 19 && slot < 3 {
            graph.node_state[slot].source_shape = Some(D2ShapeKind::Table);
            graph.node_state[slot].table_columns = 3;
        }
    }
    if case == 17 {
        graph
            .containers_mut(root)
            .get_mut(&None)
            .unwrap()
            .retain(|&node| !matches!(node, 4 | 5));
        graph.containers_mut(root).insert(Some(3), vec![4, 5]);
    }

    let edge = &mut graph.ordered_graph.edges[0];
    edge.target_arrow = case.is_multiple_of(2) || case == 13;
    edge.source_arrow = !case.is_multiple_of(2);
    for edge in &mut graph.ordered_graph.edges[1..] {
        edge.source_arrow = false;
        edge.target_arrow = false;
    }
    if case == 13 {
        graph.directions_mut(root).insert(None, Direction::Top);
    }
    if (14..=17).contains(&case) {
        graph.edge_endpoint_labels.insert(
            0,
            EdgeEndpointLabels::from_authored(
                [None, Some([35.0, 10.0])],
                None,
                [None, Some(["猫", "猫猫", "abcd", "abc"][case - 14])],
            ),
        );
    }
    if case == 21 {
        for edge in &mut graph.ordered_graph.edges[..3] {
            edge.label = Some(Label {
                text: "l".into(),
                width: 30.0,
                height: 10.0,
            });
        }
    }
    if case >= 19 {
        graph
            .edge_columns
            .insert(0, [Some(0), (case != 20).then_some(2)]);
        if case >= 21 {
            graph
                .edge_columns
                .insert(edges.len() - 1, [Some(2), Some(1)]);
        }
    }
    graph.compute_cell_size(root);
    let options = SourceEdgeLengthOptions {
        include_node_sizes: true,
        enforce_minimum_gap: case.is_multiple_of(3),
        penalize_direction: !case.is_multiple_of(4),
        abductions: None,
    };
    (graph, options)
}

#[test]
fn source_positioned_node_terms_match_go_geometry_scores_and_polling() {
    type Row = (usize, usize, String, String, String, usize);
    let rows: Vec<Row> = serde_json::from_str(if cfg!(target_arch = "aarch64") {
        include_str!("arm64.json")
    } else {
        include_str!("amd64.json")
    })
    .unwrap();
    let mut errors = Vec::new();
    for (case, node, score, turn, crossing, checkpoints) in rows {
        let (graph, options) = positioned_input(case);
        let root = graph.root();
        let checks = Cell::new(0);
        let count = || {
            checks.set(checks.get() + 1);
            None
        };
        let value = graph
            .source_node_edge_length(node, options, Cancellation::Poll(&count))
            .unwrap();
        let cost = graph.view(root).routing_costs();
        let check = |value: f64, expected: &str| format!("{:016x}", value.to_bits()) == expected;
        if !check(value, &score)
            || !check(cost.turn, &turn)
            || !check(cost.crossing, &crossing)
            || checks.get() != checkpoints
        {
            errors.push(format!("{case}/{node} -> {value:19.12} #{:016x}, expected {} #{score}, Turn {} {turn}, Crossing {} {crossing}, checks {}/{checkpoints}",value.to_bits(), f64::from_bits(u64::from_str_radix(&score,16).unwrap()), check(cost.turn, &turn), check(cost.crossing, &crossing),checks.get()));
        }
        for stop in 1..=checkpoints {
            let (graph, options) = positioned_input(case);
            checks.set(0);
            let cancel = || {
                checks.set(checks.get() + 1);
                (checks.get() == stop).then_some(CancelReason::Cancelled)
            };
            let err = graph.source_node_edge_length(node, options, Cancellation::Poll(&cancel));
            assert_eq!(checks.get(), stop, "case {case}/{node} checkpoint {stop}");
            assert_eq!(
                err.unwrap_err().kind,
                WorkErrorKind::Cancelled(CancelReason::Cancelled)
            );
        }
    }
    assert!(errors.is_empty(), "{}\n{}", errors.len(), errors.join("\n"));
}

#[test]
fn positioned_sweep_keeps_source_scores_when_moving_a_frame_with_abducted_edges() {
    let mut graph = arena(6, &[[0, 1], [2, 4], [1, 5]]);
    for (node, [x, y, width, height]) in [
        [0.0, 0.0, 250.0, 220.0],
        [450.0, 150.0, 60.0, 50.0],
        [40.0, 80.0, 60.0, 40.0],
        [130.0, 95.0, 50.0, 55.0],
        [315.0, 135.0, 50.0, 30.0],
        [450.0, 350.0, 100.0, 40.0],
    ]
    .into_iter()
    .enumerate()
    {
        let body = &mut graph.ordered_graph.nodes[node];
        body.width = width;
        body.height = height;
        graph.node_state[node].top_left = Some(Point { x, y });
    }
    let view = graph.root();
    graph.node_state[0].is_container = true;
    for slot in [2, 3] {
        graph.ordered_graph.nodes[slot].parent = Some(0);
    }
    graph
        .containers_mut(view)
        .get_mut(&None)
        .unwrap()
        .retain(|&slot| !matches!(slot, 2 | 3));
    graph.containers_mut(view).insert(Some(0), vec![2, 3]);
    graph.compute_cell_size(view);
    let abductions = [crate::layout_graph::source_views::SourceEdgeAbduction {
        identity: crate::layout_graph::source_views::SourceEdgeAbduction::new_identity(),
        edge: 0,
        original_from: Some(2),
        original_to: None,
        current_from: Some(0),
        current_to: Some(1),
    }];
    let active = || None;
    let cancellation = Cancellation::Signal(&active);
    for records in [None, Some(abductions.as_slice())] {
        let options = SourceEdgeLengthOptions {
            abductions: records,
            ..SourceEdgeLengthOptions::POSITIONED
        };
        let mut sweep = PositionedScoreSweep::new(0, options);
        let mut scores = Vec::new();
        for [x, y] in [
            [0.0, 0.0],
            [-60.0, 20.0],
            [80.0, 90.0],
            [10.0, -180.0],
            [0.0, 0.0],
        ] {
            graph.move_node_to(0, Point { x, y }).unwrap();
            let swept = sweep.score(&mut graph, cancellation, None).unwrap();
            assert_eq!(
                swept.to_bits(),
                graph
                    .source_node_edge_length(0, options, cancellation)
                    .unwrap()
                    .to_bits(),
            );
            scores.push(swept);
        }
        assert!(scores.windows(2).any(|pair| pair[0] != pair[1]));
        assert_eq!(scores.first(), scores.last());
    }
}

#[test]
fn reused_positioned_sweep_observes_every_plain_cancellation_boundary_without_a_signal() {
    let (mut graph, options) = positioned_input(17);
    let node = 0;
    let mut sweep = PositionedScoreSweep::new(node, options);
    for offset in [0.0, 20.0, 40.0] {
        graph
            .move_node_to(
                node,
                Point {
                    x: offset,
                    y: -4.25,
                },
            )
            .unwrap();
        let polls = Cell::new(0);
        let count = || {
            polls.set(polls.get() + 1);
            None
        };
        let cancellation = Cancellation::Poll(&count);
        let value = sweep.score(&mut graph, cancellation, None).unwrap();
        let sweep_polls = polls.replace(0);
        let plain = graph
            .source_node_edge_length(node, options, cancellation)
            .unwrap();
        assert_eq!(sweep_polls, polls.get());
        assert_eq!(value.to_bits(), plain.to_bits());
        for stop in 1..=sweep_polls {
            polls.set(0);
            let cancel = || {
                polls.set(polls.get() + 1);
                (polls.get() == stop).then_some(CancelReason::Cancelled)
            };
            let cancellation = Cancellation::Poll(&cancel);
            let swept = sweep.score(&mut graph, cancellation, None).unwrap_err();
            assert_eq!(polls.replace(0), stop);
            let plain = graph
                .source_node_edge_length(node, options, cancellation)
                .unwrap_err();
            assert_eq!(swept, plain);
            assert_eq!(polls.get(), stop);
        }
    }
}
