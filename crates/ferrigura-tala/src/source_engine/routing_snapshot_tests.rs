// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/{pipeline_correctness,pipeline_instrumentation}_test.go.

use std::cell::Cell;

use serde_json::json;

use super::*;
use crate::layout_graph::source_views::EdgeLabelState;
use crate::limits::CancelReason;
use crate::{Edge, Node};

fn positioned_graph(positions: &[[f64; 2]], pairs: &[[usize; 2]]) -> SourceStartup {
    let input = Graph {
        direction: None,
        nodes: (0..positions.len())
            .map(|node| Node {
                id: format!("node{node}"),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: 10.0,
                height: 10.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: pairs
            .iter()
            .enumerate()
            .map(|(edge, &[source, target])| Edge {
                id: format!("edge{edge}"),
                source: format!("node{source}"),
                target: format!("node{target}"),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
    for (slot, (&[x, y], state)) in positions.iter().zip(&mut arena.node_state).enumerate() {
        state.top_left = Some(Point { x, y });
        arena.ordered_graph.nodes[slot].id = i64::try_from(slot + 1).unwrap();
    }
    for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.id = i64::try_from(slot + 101).unwrap();
    }
    SourceStartup::new(arena, 1)
}

fn make_nan_caption() -> SourceStartup {
    let mut startup = positioned_graph(&[[0.0, 0.0], [100.0, 0.0]], &[[0, 1]]);
    startup.arena.edge_labels.insert(
        0,
        EdgeLabelState {
            percentage: f64::from_bits(0x7ff8_0000_0000_0001),
            ..EdgeLabelState::default()
        },
    );
    startup
}

fn route_mode(startup: &mut SourceStartup, capture: bool) {
    let mut guard = transaction_work(Cancellation::None).unwrap();
    startup.store_routing_snapshots = capture;
    pipeline::Workspace::run_stage(startup, pipeline::Stage::EdgeRouting, &mut guard).unwrap();
}

#[test]
fn source_routing_snapshot_copies_live_graph_without_wire_encoding() {
    let mut disabled = make_nan_caption();
    route_mode(&mut disabled, false);
    assert!(disabled.routing_stage.take_snapshots().is_none());

    let mut enabled = make_nan_caption();
    route_mode(&mut enabled, true);
    let snapshots = enabled.routing_stage.take_snapshots().unwrap();
    assert_eq!(snapshots.len(), 1);
    let snapshot = &snapshots[0];
    let graph = &snapshot.graph;
    let source = &mut enabled.arena;
    assert_eq!(graph.view(graph.root()).edges.len(), 1);
    assert!(graph.edge_labels[&0].percentage.is_nan());
    assert_eq!(graph.edge_routes[&0], source.edge_routes[&0]);
    assert_ne!(
        graph.edge_routes[&0].as_ptr(),
        source.edge_routes[&0].as_ptr()
    );
    assert_ne!(graph.node_state.as_ptr(), source.node_state.as_ptr());
    let original = graph.edge_routes[&0][0];
    source.edge_routes.get_mut(&0).unwrap()[0].x = -123.0;
    assert_eq!(graph.edge_routes[&0][0], original);
    assert!(
        !serde_json::to_value(&snapshot.visibility).unwrap()["nodes"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn source_routing_without_snapshot_capture_clears_stale_snapshots_on_first_subgraph() {
    let mut startup = make_nan_caption();
    route_mode(&mut startup, true);
    assert!(startup.routing_stage.snapshots().is_some());
    startup.force_reroute = true;
    route_mode(&mut startup, false);
    assert!(startup.routing_stage.take_snapshots().is_none());
    assert!(startup.routing_stage.completed());
}

#[test]
fn source_routing_without_subgraph_callback_keeps_the_snapshot_header() {
    let mut startup = make_nan_caption();
    route_mode(&mut startup, true);
    let header = |stage: &RouteStageState<RoutingSnapshot>| {
        let before = stage.snapshots();
        let before = before.as_ref().unwrap();
        (
            before.as_ptr(),
            before.len(),
            before.capacity(),
            before[0].graph.node_state.as_ptr(),
        )
    };
    let before = header(&startup.routing_stage);
    let route = startup.arena.edge_routes[&0].as_ptr();
    route_mode(&mut startup, false);
    assert_eq!(header(&startup.routing_stage), before);
    assert_eq!(startup.arena.edge_routes[&0].as_ptr(), route);
}

#[test]
fn source_routing_reports_cancellation_before_snapshot_capture() {
    let mut startup = make_nan_caption();
    startup.store_routing_snapshots = true;
    let before = startup.arena.edge_labels[&0].percentage.to_bits();
    let canceled = Cell::new(false);
    let cancel = || canceled.get().then_some(CancelReason::Cancelled);
    let mut guard = transaction_work(Cancellation::Poll(&cancel)).unwrap();
    canceled.set(true);
    assert_eq!(
        pipeline::Workspace::run_stage(&mut startup, pipeline::Stage::EdgeRouting, &mut guard),
        Err(Error::Cancelled),
    );
    assert!(!startup.routing_stage.completed());
    assert!(startup.routing_stage.take_snapshots().is_none());
    assert_eq!(startup.arena.view(startup.arena.root()).edges.len(), 1);
    assert_eq!(startup.arena.edge_labels[&0].percentage.to_bits(), before);
}

fn observe(name: &str, mut startup: SourceStartup) {
    route_mode(&mut startup, true);
    let snapshots = startup.routing_stage.take_snapshots().unwrap();
    let result: Vec<_> = snapshots
        .iter()
        .map(|snapshot| {
            let graph = &snapshot.graph;
            let view = graph.view(graph.root());
            let edges: Vec<_> = view
                .edges
                .iter()
                .map(|edge| {
                    let record = &graph.ordered_graph.edges[*edge];
                    let percentage = graph
                        .edge_labels
                        .get(edge)
                        .map_or(0.0, |label| label.percentage);
                    let endpoints =
                        [record.from, record.to].map(|slot| graph.ordered_graph.nodes[slot].id);
                    json!({
                        "endpoints": endpoints,
                        "points": graph.edge_routes.get(edge).map_or(&[][..], |points| points.as_slice()),
                        "percentageBits": format!("{:016x}", percentage.to_bits()),
                    })
                })
                .collect();
            json!({ "edges": edges, "visibility": &snapshot.visibility })
        })
        .collect();
    let row = json!({ "name": name, "snapshots": result });
    println!("TALA_SOURCE_ROUTING_SNAPSHOT {row}");
}

#[test]
fn source_routing_snapshots_match_pinned_go() {
    if std::env::var_os("TALA_SOURCE_ROUTING_SNAPSHOT").is_none() {
        return;
    }
    observe("nan-caption", make_nan_caption());
    observe("loop", positioned_graph(&[[0.0, 0.0]], &[[0, 0]]));
    observe(
        "disconnected",
        positioned_graph(
            &[[0.0, 0.0], [100.0, 0.0], [0.0, 250.0], [100.0, 250.0]],
            &[[0, 1], [2, 3]],
        ),
    );
}
