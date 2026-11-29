// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline_correctness_test.go and
// internal/packing/correctness_test.go.

use serde_json::{Value, json};

use super::super::super::super::super::preflight::PreflightError;
use super::super::super::GraphRouteObservers;
use super::{Cancellation, Error, GraphArena, SourceGraphRoute, arena};
use crate::limits::WorkGuard;

fn raw_graph(routes: Vec<Value>) -> GraphArena {
    let edges = routes
        .into_iter()
        .enumerate()
        .map(|(slot, points)| json!({ "id": slot + 101, "from": 1, "to": 2, "points": points }))
        .collect::<Vec<_>>();
    let wire = json!({
        "nodes": [
            { "id": 1, "width": 10, "height": 10, "topLeft": { "x": 0, "y": 0 } },
            { "id": 2, "width": 10, "height": 10, "topLeft": { "x": 100, "y": 0 } }
        ],
        "edges": edges,
        "containers": { "0": [1, 2] }
    });
    let mut graph = arena(0, &[]);
    GraphArena::unmarshal_source_graph(
        wire.to_string().as_bytes(),
        Some(&mut graph),
        Some(Cancellation::None),
    )
    .unwrap();
    graph
}

#[test]
fn source_route_readiness_checks_original_empty_complete_partial_and_null_cases() {
    let complete = json!([{ "x": 10, "y": 5 }, { "x": 20, "y": 5 }]);
    let cases = [
        ("empty", vec![], Ok(true), false),
        ("complete", vec![complete.clone()], Ok(true), true),
        (
            "partial",
            vec![complete.clone(), json!([])],
            Err(Error::InvalidGraph),
            false,
        ),
        (
            "null",
            vec![complete, json!([null, { "x": 20, "y": 5 }])],
            Err(Error::InvalidGraph),
            false,
        ),
    ];
    for (name, routes, status, ready) in cases {
        let mut graph = raw_graph(routes);
        let root = graph.root();
        let mut completions = 0;
        let before = graph.edge_routes.clone();
        let backing = graph
            .edge_routes
            .iter()
            .map(|(&slot, points)| (slot, points.as_ptr()))
            .collect::<Vec<_>>();
        if name == "null" {
            assert!(matches!(
                graph.validate_source_view(root, Cancellation::None, "EdgeRouting"),
                Err(PreflightError::MissingRecord("edge route point"))
            ));
        }
        assert_eq!(
            graph.route_source_graph_components(
                root,
                SourceGraphRoute {
                    previously_completed: true,
                    force_reroute: false,
                },
                Cancellation::None,
                GraphRouteObservers {
                    routing_completed: Some(&mut || completions += 1),
                    subgraph_routed: Some(&mut |_: &GraphArena, _, _| panic!(
                        "readiness must run before route search"
                    )),
                    ..GraphRouteObservers::default()
                },
            ),
            status,
            "{name}"
        );
        assert_eq!(completions, usize::from(ready), "{name}");
        let mut packing = WorkGuard::new(Cancellation::None, "BinPack", i64::MAX).unwrap();
        assert_eq!(
            graph
                .source_packing_inventory(root, None, &mut packing)
                .map(|inventory| inventory.routes_placed),
            status.map(|_| ready),
            "{name}"
        );
        assert_eq!(graph.edge_routes, before, "{name}");
        for (slot, original) in backing {
            assert_eq!(graph.edge_routes[&slot].as_ptr(), original, "{name}");
        }
        println!(
            "TALA_SOURCE_ROUTE_READINESS {name} ready={ready} error={}",
            status.is_err()
        );
    }
}

#[test]
fn source_pack_rejects_original_single_and_null_routes_atomically() {
    for (name, points) in [
        ("one_point", json!([{ "x": 10, "y": 5 }])),
        ("nil_point", json!([{ "x": 10, "y": 5 }, null])),
    ] {
        let mut graph = raw_graph(vec![points]);
        let root = graph.root();
        let position = graph.node_state[0].top_left;
        let before = graph.edge_routes[&0].clone();
        let backing = graph.edge_routes[&0].as_ptr();
        let mut work = WorkGuard::new(Cancellation::None, "BinPack", i64::MAX).unwrap();
        assert_eq!(
            graph.source_packing_inventory(root, None, &mut work),
            Err(Error::InvalidGraph),
            "{name}"
        );
        let expected_work = if name == "one_point" { 3 } else { 5 };
        assert_eq!(work.used(), expected_work);
        assert_eq!(
            graph.source_bin_pack(root, Cancellation::None),
            Err(Error::InvalidGraph)
        );
        assert_eq!(graph.node_state[0].top_left, position);
        assert_eq!(graph.edge_routes[&0], before);
        assert_eq!(graph.edge_routes[&0].as_ptr(), backing);
        println!("TALA_SOURCE_PACK_MALFORMED_ROUTE {name} work={expected_work} rollback=true");
    }
}
