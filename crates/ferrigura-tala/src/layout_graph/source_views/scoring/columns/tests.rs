// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_runtime_test.go.
use std::cell::Cell;

use super::super::super::tests::arena;
use super::*;
use crate::Point;
use crate::limits::{CancelReason, WorkErrorKind};
use crate::node_shape::D2ShapeKind;

#[test]
fn source_column_crossing_cancels_at_original_inner_scan_checkpoint() {
    let pairs = (1..=130).map(|node| [0, node]).collect::<Vec<_>>();
    let mut graph = arena(131, &pairs);
    let root = graph.root();
    for (index, body) in graph.ordered_graph.nodes.iter_mut().enumerate() {
        body.width = 40.0;
        body.height = 40.0;
        graph.node_state[index].source_shape = Some(D2ShapeKind::Table);
        graph.node_state[index].table_columns = 1;
        graph.node_state[index].top_left = Some(if index == 0 {
            Point { x: 0.0, y: 0.0 }
        } else {
            Point {
                x: 100.0,
                y: f64::from(u32::try_from(index - 1).unwrap()) * 50.0,
            }
        });
    }
    for edge in 0..130 {
        graph.edge_columns.insert(edge, [Some(0); 2]);
    }
    graph.compute_cell_size(root);
    let checks = Cell::new(0);
    let cancel = || {
        checks.set(checks.get() + 1);
        (checks.get() == 8).then_some(CancelReason::Cancelled)
    };
    let error = graph
        .source_column_crossing_cost(0, None, Cancellation::Poll(&cancel))
        .unwrap_err();
    assert_eq!(
        error.kind,
        WorkErrorKind::Cancelled(CancelReason::Cancelled)
    );
    assert_eq!(error.location, "EdgeLength");
    assert_eq!(checks.get(), 8);
    assert_eq!(
        graph
            .source_column_crossing_cost(0, None, Cancellation::None)
            .unwrap(),
        0.0
    );
}

#[test]
fn source_column_cost_and_concrete_ports_match_go() {
    type Row = (usize, String, usize, String);
    let rows: Vec<Row> = serde_json::from_str(include_str!("fixtures.json")).unwrap();
    for (case, expected, expected_checks, expected_ports) in rows {
        let mut graph = arena(5, &[[0, 1], [0, 2], [0, 3], [0, 4], [0, 2]]);
        let root = graph.root();
        for (node, [x, y, width, height]) in [
            [0.25, -5.125, 90.3, 84.3],
            [200.25, 22.4, 100.0, 56.0],
            [200.1, 10.0, 90.0, 64.0],
            [5.75, 115.5, 105.0, 56.0],
            [-260.5, 60.132, 90.0, 80.0],
        ]
        .into_iter()
        .enumerate()
        {
            graph.ordered_graph.nodes[node].width = width;
            graph.ordered_graph.nodes[node].height = height;
            graph.node_state[node].top_left = Some(Point { x, y });
            graph.node_state[node].source_shape = Some(D2ShapeKind::Table);
            graph.node_state[node].table_columns = 3;
        }
        if case == 5 {
            graph.node_state[2].source_shape = Some(D2ShapeKind::Square);
        }
        if case == 6 {
            graph.node_state[2].top_left = None;
        }
        for slot in 0..5 {
            graph.edge_columns.insert(
                slot,
                [
                    (slot != 3).then_some(slot * 2 % 3),
                    (case != 4 || slot != 4).then_some((slot + 2) % 3),
                ],
            );
        }
        let mut abductions = Vec::new();
        if matches!(case, 1..=3) {
            let movement = |edge, original_from, original_to| SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge,
                original_from,
                original_to,
                current_from: None,
                current_to: None,
            };
            abductions.push(movement(0, None, Some(4)));
            if case == 2 {
                abductions.push(movement(0, Some(3), None));
            }
            if case == 3 {
                abductions.push(movement(1, None, Some(1)));
            }
        }
        graph.compute_cell_size(root);
        let checks = Cell::new(0);
        let poll = || {
            checks.set(checks.get() + 1);
            None
        };
        let moves = (!abductions.is_empty()).then_some(abductions.as_slice());
        let actual = graph
            .source_column_crossing_cost(0, moves, Cancellation::Poll(&poll))
            .unwrap();
        assert_eq!(
            format!("{:016x}", actual.to_bits()),
            expected,
            "case {case}"
        );
        assert_eq!(checks.get(), expected_checks, "case {case}");
        for stop in 1..=expected_checks {
            checks.set(0);
            let cancel = || {
                checks.set(checks.get() + 1);
                (checks.get() >= stop).then_some(CancelReason::Cancelled)
            };
            let error = graph
                .source_column_crossing_cost(0, moves, Cancellation::Poll(&cancel))
                .unwrap_err();
            assert_eq!(
                error.kind,
                WorkErrorKind::Cancelled(CancelReason::Cancelled)
            );
            assert_eq!(checks.get(), stop);
        }

        let mut digest = 0xcbf2_9ce4_8422_2325_u64;
        let mut add = |value: u64| digest = (digest ^ value).wrapping_mul(0x0100_0000_01b3);
        for slot in 0..5 {
            let endpoints = abductions
                .iter()
                .rev()
                .find(|record| record.edge == slot)
                .map_or([None; 2], |r| [r.original_from, r.original_to]);
            let facing = graph.source_facing_column_ports(slot, endpoints);
            add(u64::from_ne_bytes(
                i64::from(facing.orientation.unwrap_or_default()).to_ne_bytes(),
            ));
            for port in facing.ports {
                add(u64::from(port.is_some()));
                if let Some(port) = port {
                    add(port.x.to_bits());
                    add(port.y.to_bits());
                }
            }
        }
        assert_eq!(format!("{digest:016x}"), expected_ports, "case {case}");
    }
}
