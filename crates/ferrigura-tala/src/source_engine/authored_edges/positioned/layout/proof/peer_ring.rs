// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/selected_routes_test.go.

use serde::Deserialize;

use super::{AuthoredLayoutScenario, AuthoredPositionedGraph, observe};
use crate::Point;

#[derive(Deserialize)]
struct PeerRing {
    name: String,
    input: AuthoredPositionedGraph,
    boxes: [[f64; 4]; 4],
    routes: [[Point; 4]; 4],
}

#[test]
fn default_selected_peer_ring_keeps_four_centered_dogleg_arrivals() {
    let case: PeerRing = serde_json::from_str(include_str!("../peer-ring.json")).unwrap();
    assert_eq!(case.name, "TestBidirectionalPeerRingKeepsCenteredArrivals");
    let graph = &case.input.graph;
    let arrivals: Vec<_> = graph
        .edges
        .iter()
        .map(|edge| {
            let source = matches!(edge.source.as_str(), "B" | "D");
            let owner = if source { &edge.source } else { &edge.target };
            assert!(matches!(owner.as_str(), "B" | "D"));
            let slot = graph
                .nodes
                .iter()
                .position(|node| &node.id == owner)
                .unwrap();
            (slot, source)
        })
        .collect();
    let actual = observe(AuthoredLayoutScenario {
        input: case.input,
        graph_seeds: None,
        seeds: None,
    })
    .unwrap();
    let boxes: Vec<_> = actual
        .objects
        .iter()
        .map(|object| {
            let [x, y] = object.top_left.unwrap();
            let [w, h] = object.size.unwrap();
            [x, y, w, h]
        })
        .collect();
    assert_eq!(boxes, case.boxes);
    assert_eq!(actual.edges.len(), 4);
    for (slot, (edge, (owner, from))) in actual.edges.into_iter().zip(arrivals).enumerate() {
        let points: Vec<_> = edge.points.into_iter().map(Option::unwrap).collect();
        assert_eq!(points, case.routes[slot]);
        let [x, y, w, h] = boxes[owner];
        let port = points[if from { 0 } else { 3 }];
        assert_eq!(port.x, x + w / 2.0);
        assert!(port.y == y || port.y == y + h);
    }
}
