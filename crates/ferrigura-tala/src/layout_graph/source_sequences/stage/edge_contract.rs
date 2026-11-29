// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/layoutgraph/edge_test.go.

use std::collections::HashSet;

use super::{Discovery, GraphArena, StepGraph};
use crate::layout_graph::LayoutGraph;
use crate::limits::Cancellation;

#[test]
fn source_edge_targets_only_the_source_arrow_endpoint() {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(
        br#"{
          "nodes":[{"id":1,"width":10,"height":10},{"id":2,"width":10,"height":10},{"id":3,"width":10,"height":10}],
          "edges":[{"id":-1,"originalId":0,"from":1,"to":2,"sourceArrowhead":"triangle","targetArrowhead":"none"}]
        }"#,
        Some(&mut arena),
        Some(Cancellation::None),
    )
    .unwrap();
    let graph = Discovery {
        arena: &arena,
        active: &HashSet::from([0, 1, 2]),
    };
    let edge = graph.step_edge(0).unwrap();
    let targeted = [0, 1, 2].map(|node| edge.points_to(node));
    assert_eq!(targeted, [true, false, false]);
    println!(
        "TALA_LAYOUTGRAPH_EDGE_STATE {}",
        serde_json::json!(["source arrow endpoint", targeted])
    );
}
