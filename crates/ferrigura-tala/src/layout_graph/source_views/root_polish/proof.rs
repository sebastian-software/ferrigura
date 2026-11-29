// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::Serialize;

use super::*;
use crate::layout_graph::source_views::label_placement::proof::SourcePlaceLabelScenario;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scenario {
    operation: Operation,
    fixture: SourcePlaceLabelScenario,
    authored: SourcePolishAuthored,
    root_hierarchy: bool,
    nodes: Vec<NodeFacts>,
    edges: Vec<EdgeFacts>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Operation {
    Near,
    Frame,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeFacts {
    id: i64,
    near: Vec<i64>,
    fixed: Option<Point>,
    desired_width: Option<f64>,
    desired_height: Option<f64>,
    caption_text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgeFacts {
    id: i64,
    keep_explicit: bool,
    capacity: usize,
}

#[derive(Serialize)]
struct Observation {
    nodes: Vec<NodeObservation>,
    edges: Vec<EdgeObservation>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeObservation {
    id: i64,
    body: [String; 4],
    position_preserved: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EdgeObservation {
    id: i64,
    points: Vec<[String; 2]>,
    capacity: usize,
    backing_preserved: bool,
}

#[test]
fn source_root_polish_matches_pinned_go() {
    let Some(path) = std::env::var_os("TALA_ROOT_POLISH_INPUT") else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let rows: Vec<Scenario> = serde_json::from_slice(&bytes).unwrap();
    for row in rows {
        let result = observe(row);
        println!(
            "TALA_SOURCE_ROOT_POLISH {}",
            serde_json::to_string(&result).unwrap()
        );
    }
}

fn observe(row: Scenario) -> Observation {
    let mut arena = row.fixture.arena().unwrap();
    let view = arena.root();
    arena.view_mut(view).is_root_hierarchy = row.root_hierarchy;
    let nodes: HashMap<_, _> = arena
        .ordered_graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    for node in row.nodes {
        let slot = nodes[&node.id];
        let body = &mut arena.ordered_graph.nodes[slot];
        body.fixed_top_left = node.fixed;
        body.desired_width = node.desired_width;
        body.desired_height = node.desired_height;
        if let Some(text) = node.caption_text {
            body.label.as_mut().unwrap().text = text;
        }
        arena.node_state[slot]
            .nears
            .extend(node.near.into_iter().map(|id| nodes[&id]));
    }
    let edges: HashMap<_, _> = arena
        .ordered_graph
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (edge.id, slot))
        .collect();
    for edge in row.edges {
        let slot = edges[&edge.id];
        arena
            .sequence_edge_facts
            .entry(slot)
            .or_default()
            .keep_explicit = edge.keep_explicit;
        let points = arena.edge_routes.remove(&slot).unwrap_or_default();
        assert!(points.len() <= edge.capacity);
        if edge.capacity != 0 {
            let mut exact = Vec::with_capacity(edge.capacity);
            exact.extend(points);
            arena.edge_routes.insert(slot, exact);
        }
    }
    let backing = |arena: &GraphArena, edge| arena.edge_routes.get(&edge).map(Vec::as_ptr);
    let old_nodes: Vec<_> = arena
        .view(view)
        .nodes
        .iter()
        .map(|&node| arena.node_state[node].position_identity)
        .collect();
    let old_edges: Vec<_> = arena
        .view(view)
        .edges
        .iter()
        .map(|&edge| backing(&arena, edge))
        .collect();
    match row.operation {
        Operation::Near => arena.tighten_source_pinned_near(view, &row.authored),
        Operation::Frame => arena.clear_source_pinned_frame_neighbor(view, &row.authored),
    }
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let nodes = arena
        .view(view)
        .nodes
        .iter()
        .zip(old_nodes)
        .map(|(&node, before)| {
            let body = arena.node_box(node).unwrap().unwrap();
            NodeObservation {
                id: arena.ordered_graph.nodes[node].id,
                body: [body.x, body.y, body.width, body.height].map(bits),
                position_preserved: arena.node_state[node].position_identity == before,
            }
        })
        .collect();
    let edges = arena
        .view(view)
        .edges
        .iter()
        .zip(old_edges)
        .map(|(&edge, before)| {
            let route = arena.edge_routes.get(&edge);
            EdgeObservation {
                id: arena.ordered_graph.edges[edge].id,
                points: route
                    .into_iter()
                    .flatten()
                    .map(|point| [point.x, point.y].map(bits))
                    .collect(),
                capacity: route.map_or(0, Vec::capacity),
                backing_preserved: before == backing(&arena, edge),
            }
        })
        .collect();
    Observation { nodes, edges }
}

// These are pre-operation winners captured by check-source-root-polish.mjs,
// using the diagrams and seeds from the two named Go tests.
fn pinned_named() -> [Scenario; 3] {
    serde_json::from_str(include_str!("testdata/pinned-named.json")).unwrap()
}

fn values<const N: usize>(bits: &[String; N]) -> [f64; N] {
    std::array::from_fn(|index| f64::from_bits(u64::from_str_radix(&bits[index], 16).unwrap()))
}

#[test]
fn source_pinned_near_closes_only_the_requested_gap() {
    let [near, _, _] = pinned_named();
    let actual = observe(near);
    assert_eq!(actual.nodes.len(), 4);
    for (id, position) in [
        (3040892372, [300., 350.]), // Anchor
        (1121529980, [270., 432.]), // Job
        (155512425, [270., 264.]),  // t0
        (138734806, [270., 178.]),  // t1
    ] {
        let node = actual.nodes.iter().find(|node| node.id == id).unwrap();
        assert_eq!(values(&node.body)[..2], position);
        assert_eq!(node.position_preserved, id != 1121529980);
    }
}

#[test]
fn source_pinned_frame_clears_neighbor_with_its_authored_height() {
    let [_, overlapping, clear] = pinned_named();
    for (scenario, store_x, frame_width) in [(overlapping, 500., 210.), (clear, 700., 390.)] {
        let actual = observe(scenario);
        let node = |id| values(&actual.nodes.iter().find(|node| node.id == id).unwrap().body);
        let frame = node(2708682725);
        let intake = node(4050584432);
        let audit = node(4100917289);
        let store = node(1839410638);
        assert_eq!(frame, [200., 0., frame_width, 400.]);
        assert_eq!(store[..2], [store_x, 40.]);
        assert!(frame[0] + frame[2] + NODE_GAP <= store[0]);
        let [start, end] = actual.edges[0]
            .points
            .iter()
            .map(values)
            .collect::<Vec<_>>()[..]
        else {
            panic!("expected a straight connection");
        };
        if store_x == 700. {
            assert_eq!(end[0] - start[0], 90.);
            assert_eq!(end[1], start[1]);
            assert_eq!(intake[1], audit[1]);
        } else {
            assert_eq!(end[1] - start[1], 90.);
            assert_eq!(start[0], intake[0] + intake[2] / 2.);
            assert_eq!(end[0], audit[0] + audit[2] / 2.);
            assert_eq!(start[1], intake[1] + intake[3]);
            assert_eq!(end[1], audit[1]);
        }
    }
}
