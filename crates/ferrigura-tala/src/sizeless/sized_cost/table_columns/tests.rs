// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_runtime_test.go.

use std::cell::Cell;

use super::EdgeCost;
use crate::layout_graph::source_views::table_ports::{ColumnAbduction, ColumnConnection};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkErrorKind};
use crate::node_shape::PortShape;
use crate::{Edge, Graph, Node, NodeGeometry, Point};

#[test]
fn table_column_cost_cancels_during_the_crossing_pair_scan() {
    let mut geometry = vec![body(0, 0.0, 0.0)];
    geometry.extend((0..130).map(|index| body(index + 1, 100.0, f64::from(index * 50))));
    let links: Vec<_> = (1..geometry.len()).map(|peer| [0, peer]).collect();
    let mut scorer = scorer(&geometry, &links);
    scorer.table_ports.shapes.fill(PortShape::Table(1));

    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() > 7).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        scorer.table_column_crossing(0, &geometry, Cancellation::Poll(&cancel)),
        Err(WorkError {
            location: "EdgeLength",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        })
    );
    assert_eq!(polls.get(), 8);

    polls.set(0);
    let count = || {
        polls.set(polls.get() + 1);
        None
    };
    assert_eq!(
        scorer.table_column_crossing(0, &geometry, Cancellation::Poll(&count)),
        Ok(0.0)
    );
    assert_eq!(polls.get(), 204);
}

#[test]
fn column_crossings_use_live_ports_and_the_last_matching_abduction() {
    let geometry = [
        body(0, 0.0, 0.0),
        body(1, 100.0, -40.0),
        body(2, 100.0, 80.0),
    ];
    let mut scorer = scorer(&geometry, &[[0, 2], [0, 1], [0, 1]]);
    scorer.table_ports.shapes.fill(PortShape::Table(2));
    let links = &mut scorer.table_ports.connections;
    links[1].as_mut().unwrap().columns = [Some(1), Some(0)];
    links[2].as_mut().unwrap().columns = [Some(1), None];

    let crossing = 0x4011_b1d9_2b7f_e08b;
    let abduction = |edge, target| ColumnAbduction {
        edge,
        endpoints: [None, Some(target)],
    };
    let scenarios = [
        (vec![], crossing),
        (vec![abduction(0, 1), abduction(1, 2)], 0),
        (vec![abduction(0, 1), abduction(0, 2)], crossing),
        (vec![abduction(0, 0)], 0),
    ];
    for (abductions, expected) in scenarios {
        scorer.table_ports.abductions = abductions;
        let score = scorer
            .table_column_crossing(0, &geometry, Cancellation::None)
            .unwrap();
        assert_eq!(score.to_bits(), expected);
    }

    let links = &scorer.table_ports.connections;
    let segment = |index: usize| {
        scorer
            .table_ports
            .facing_segment(links[index].unwrap(), [None, None], &geometry)
    };
    assert_eq!(
        segment(0),
        Some([Point { x: 40.0, y: 20.0 }, Point { x: 100.0, y: 100.0 }])
    );
    assert_eq!(
        segment(1),
        Some([Point { x: 40.0, y: 33.0 }, Point { x: 100.0, y: -20.0 }])
    );
    assert_eq!(segment(2), None);
}

fn scorer(geometry: &[NodeGeometry], edges: &[[usize; 2]]) -> EdgeCost {
    let graph = Graph {
        direction: None,
        nodes: geometry
            .iter()
            .map(|body| Node {
                id: body.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "sql_table".to_owned(),
                width: body.width,
                height: body.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .iter()
            .enumerate()
            .map(|(index, &[from, to])| Edge {
                id: index.to_string(),
                source: geometry[from].id.clone(),
                target: geometry[to].id.clone(),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let order: Vec<_> = (0..geometry.len()).collect();
    let mut scorer = EdgeCost::new(&graph, geometry, 40.0, &order).unwrap();
    assert!(
        scorer
            .table_ports
            .shapes
            .iter()
            .all(|shape| *shape == PortShape::Table(0))
    );
    scorer.table_ports.connections = edges
        .iter()
        .map(|&endpoints| {
            Some(ColumnConnection {
                endpoints,
                columns: [Some(0), Some(0)],
            })
        })
        .collect();
    scorer
}

fn body(id: u32, x: f64, y: f64) -> NodeGeometry {
    NodeGeometry {
        id: id.to_string(),
        x,
        y,
        width: 40.0,
        height: 40.0,
    }
}
