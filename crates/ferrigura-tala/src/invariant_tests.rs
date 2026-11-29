// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use std::{
    cell::Cell,
    fmt,
    panic::panic_any,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::*;
use crate::limits::Cancellation;

struct Payload(Arc<AtomicBool>);

impl fmt::Display for Payload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.store(true, Ordering::Relaxed);
        formatter.write_str("SECRET diagram data\ngoroutine 1 [running]:\n/private/path.go:10")
    }
}

impl fmt::Debug for Payload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

#[test]
fn source_entry_recovery_does_not_format_the_panic_payload() {
    let formatted = Arc::new(AtomicBool::new(false));
    let error = recover_source_invariant("test", || -> Result<(), Error> {
        panic_any(Payload(Arc::clone(&formatted)));
    })
    .unwrap_err();
    assert_eq!(error, Error::InternalInvariant("test"));
    assert_eq!(
        error.to_string(),
        "TALA test failed due to an internal invariant"
    );
    assert!(!formatted.load(Ordering::Relaxed));
}

#[test]
fn public_layout_returns_a_static_invariant_error() {
    let (graph, _) = positioned_fixture();
    let before = format!("{graph:?}");
    let formatted = Arc::new(AtomicBool::new(false));
    let error = layout_with_options(&graph, None, &default_options(), || {
        panic_any(Payload(Arc::clone(&formatted)));
    })
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "TALA layout failed due to an internal invariant"
    );
    assert_eq!(format!("{graph:?}"), before);
    assert!(!formatted.load(Ordering::Relaxed));
}

#[test]
fn public_positioned_edge_routing_leaves_the_existing_patch_intact_on_panic() {
    let (graph, layout) = positioned_fixture();
    let requested = [&graph.edges[0]];
    let calls = Cell::new(0);
    let count = || {
        calls.set(calls.get() + 1);
        None
    };
    let mut routed = layout.clone();
    route_edges(&graph, &mut routed, &requested, Cancellation::Poll(&count)).unwrap();
    assert_ne!(routed, layout);
    let final_check = calls.get();
    assert!(final_check > 1);

    let formatted = Arc::new(AtomicBool::new(false));
    calls.set(0);
    let pause_at_commit = || {
        count();
        if calls.get() == final_check {
            panic_any(Payload(Arc::clone(&formatted)));
        }
        None
    };
    let mut unchanged = layout.clone();
    let error = route_edges(
        &graph,
        &mut unchanged,
        &requested,
        Cancellation::Poll(&pause_at_commit),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "TALA edge routing failed due to an internal invariant"
    );
    assert_eq!(calls.get(), final_check);
    assert_eq!(unchanged, layout);
    assert!(!formatted.load(Ordering::Relaxed));
}

fn positioned_fixture() -> (Graph, PositionedLayout) {
    let graph: Graph = serde_json::from_str(
        r#"{
            "nodes":[
                {"id":"a","shape":"rect","isGroup":false,"width":40,"height":40,"label":"","labelWidth":0,"labelHeight":0},
                {"id":"b","shape":"rect","isGroup":false,"width":40,"height":40,"label":"","labelWidth":0,"labelHeight":0}
            ],
            "edges":[
                {"id":"edge","source":"a","target":"b","sourceArrow":false,"targetArrow":true,"label":"","labelWidth":0,"labelHeight":0}
            ]
        }"#,
    )
    .unwrap();
    let nodes = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(idx, node)| NodeGeometry {
            id: node.id.clone(),
            x: if idx == 0 { 0.0 } else { 180.0 },
            y: 0.0,
            width: node.width,
            height: node.height,
        })
        .collect();
    let edges = vec![PositionedRoute {
        id: "edge".into(),
        points: vec![
            Point { x: 40.0, y: 20.0 },
            Point { x: 80.0, y: 50.0 },
            Point { x: 180.0, y: 20.0 },
        ],
        label: None,
        is_curve: false,
    }];
    (graph, PositionedLayout { nodes, edges })
}
