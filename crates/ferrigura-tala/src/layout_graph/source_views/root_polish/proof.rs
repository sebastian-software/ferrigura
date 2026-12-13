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
    IsolatedDecoration,
    CrowdedCaptions,
    StepConnectors,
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
    sequence: Option<usize>,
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
    caption_position: Option<i8>,
    caption_box: Option<[String; 4]>,
    icon_position: Option<i8>,
    icon_box: Option<[String; 4]>,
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
#[ignore = "parity: needs TALA_ROOT_POLISH_INPUT from the pinned Go oracle"]
fn source_root_polish_matches_pinned_go() {
    let path = std::env::var_os("TALA_ROOT_POLISH_INPUT").expect("set TALA_ROOT_POLISH_INPUT");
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
        arena.node_state[slot].sequence = node.sequence.map(super::super::SequenceId);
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
    let backing =
        |arena: &GraphArena, edge| arena.edge_routes.get(&edge).map(|points| points.as_ptr());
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
        Operation::IsolatedDecoration => {
            arena.clear_source_isolated_frame_decoration(view, &row.authored)
        }
        Operation::CrowdedCaptions => arena.clear_source_crowded_captions(view, &row.authored),
        Operation::StepConnectors => {
            arena.clear_source_step_connector_decorations(view, &row.authored)
        }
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
                caption_position: arena.label_position(node),
                caption_box: arena
                    .rendered_polish_caption(node)
                    .map(|body| [body.x, body.y, body.width, body.height].map(bits)),
                icon_position: arena.icon_position(node),
                icon_box: arena
                    .rendered_polish_decorations(node)
                    .and_then(|item| item.icon)
                    .map(|body| [body.x, body.y, body.width, body.height].map(bits)),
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
                capacity: route.map_or(0, |points| points.capacity()),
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

// Inputs immediately before each source polishing operation, from the Go replay.
fn decoration_named() -> [Scenario; 12] {
    serde_json::from_str(include_str!("testdata/decoration-named.json")).unwrap()
}

#[test]
fn source_anchored_caption_uses_space_inside_the_existing_frame() {
    let [left, right, circle, oval, ..] = decoration_named();
    for (scenario, frame_size) in [
        (left, [664., 180.]),
        (right, [664., 180.]),
        (circle, [812., 812.]),
        (oval, [939., 313.]),
    ] {
        let actual = observe(scenario);
        let frame = values(&actual.nodes[0].body);
        let child = values(&actual.nodes[1].body);
        let caption = values(actual.nodes[1].caption_box.as_ref().unwrap());
        assert_eq!(frame[2..], frame_size);
        assert_eq!(child[2..], [80., 60.]);
        assert!(caption[0] >= frame[0] + NODE_GAP);
        assert!(caption[0] + caption[2] <= frame[0] + frame[2] - NODE_GAP);
        assert!(actual.nodes[1].position_preserved);
    }
}

#[test]
fn source_isolated_oval_clears_title_without_growing() {
    let [_, _, _, _, oval, ..] = decoration_named();
    let actual = observe(oval);
    let frame = values(&actual.nodes[0].body);
    let child = values(&actual.nodes[1].body);
    let title = values(actual.nodes[0].caption_box.as_ref().unwrap());
    assert_eq!(frame[2..], [319., 173.]);
    assert!(title[1] + title[3] + PADDING <= child[1]);
    assert_eq!(child[..2], [100., 72.]);
}

#[test]
fn source_isolated_frame_clears_centered_icon_only_with_room() {
    let [_, _, _, _, _, short, tall, ..] = decoration_named();
    for (scenario, height, child_top) in [(short, 213., 74.), (tall, 320., 58.)] {
        let actual = observe(scenario);
        let frame = values(&actual.nodes[0].body);
        let child = values(&actual.nodes[1].body);
        assert_eq!(frame[2..], [268., height]);
        assert_eq!(child[0], frame[0] + 74.);
        assert_eq!(child[1], frame[1] + child_top);
    }
}

#[test]
fn source_fused_step_captions_use_empty_space_within_frame() {
    let [_, _, _, _, _, _, _, fused, ..] = decoration_named();
    let actual = observe(fused);
    assert!(actual.edges.is_empty());
    assert_eq!(actual.nodes.len(), 6);
    let frame = values(&actual.nodes[0].body);
    assert_eq!([frame[2] + 2., frame[3] + 2.], [647., 182.]); // Rendered stroke.
    let mut captions = Vec::new();
    for node in &actual.nodes[1..] {
        let [x, y, width, height] = values(node.caption_box.as_ref().unwrap());
        let caption = Box {
            x,
            y,
            width,
            height,
        };
        assert!(
            !captions
                .iter()
                .any(|&other| boxes_overlap(caption, other, 0.0))
        );
        captions.push(caption);
    }
    assert_eq!(actual.nodes[1].caption_position, Some(12));
}

#[test]
fn source_crowded_caption_respects_fixed_icon_and_layout_scope() {
    let [_, _, _, _, _, _, _, _, framed, board, fixed, connected] = decoration_named();
    for (scenario, lead_id, gate_id, caption) in [
        (framed, 1830192167, 3451666074, 2),
        (board, 2759136847, 2525837106, 11),
        (fixed, 1830192167, 3451666074, 11),
        (connected, 1830192167, 3451666074, 11),
    ] {
        let actual = observe(scenario);
        let node = |id| actual.nodes.iter().find(|node| node.id == id).unwrap();
        assert_eq!(node(lead_id).caption_position, Some(caption));
        assert_eq!(node(gate_id).icon_position, Some(2));
        assert!(actual.nodes.iter().all(|node| node.position_preserved));
    }
}

fn step_named() -> [Scenario; 15] {
    serde_json::from_str(include_str!("testdata/step-named.json")).unwrap()
}

#[test]
fn source_step_connector_clears_anchored_decoration() {
    let [caption, icon, opacity, leading, collapsed, ..] = step_named();
    for case in [caption, icon, opacity, leading, collapsed] {
        let actual = observe(case);
        assert_eq!(actual.nodes.len(), 3);
        assert_eq!(actual.edges.len(), 2);
        let middle = &actual.nodes[1];
        let [left_x, left_y, left_width, left_height] = values(&middle.body);
        let [right_x, ..] = values(&actual.nodes[2].body);
        let [start, end] = actual.edges[1]
            .points
            .iter()
            .map(values)
            .collect::<Vec<_>>()[..]
        else {
            panic!("expected a straight connector");
        };
        assert_eq!(start[1], end[1]);
        assert_eq!(actual.edges[0].points.len(), 2);
        assert_eq!(
            values(&actual.edges[0].points[0])[1],
            left_y + (left_height / 2.).trunc()
        );
        assert!(actual.edges[0].backing_preserved);
        assert!(!actual.edges[1].backing_preserved);
        let [x, y, width, height] = values(
            middle
                .icon_box
                .as_ref()
                .or(middle.caption_box.as_ref())
                .unwrap(),
        );
        let shaft = Box {
            x: start[0],
            y: start[1] - 1.0,
            width: end[0] - start[0],
            height: 2.0,
        };
        assert!(!boxes_overlap(
            shaft,
            Box {
                x,
                y,
                width,
                height
            },
            0.0
        ));
        let wedge = crate::node_shape::step_wedge_width(left_width);
        assert_eq!(shaft.width, right_x - (left_x + left_width) + wedge);
        let dy = start[1] - left_y;
        let offset = wedge * (1.0 - (2.0 * dy / left_height - 1.0).abs());
        assert!((start[0] - (left_x + left_width - wedge + offset)).abs() <= 1.0);
        assert!((end[0] - (right_x + offset)).abs() <= 1.0);
    }
}

#[test]
fn source_uncertain_step_caption_centerline() {
    for (index, input) in step_named().into_iter().skip(5).enumerate() {
        let actual = observe(input);
        assert_eq!(actual.edges.len(), 2);
        let [start, end] = actual.edges[1]
            .points
            .iter()
            .map(values)
            .collect::<Vec<_>>()[..]
        else {
            panic!("expected a straight connector");
        };
        let [_, y, _, height] = values(&actual.nodes[1].body);
        assert_eq!(start[1] != y + height / 2.0, index < 3);
        assert_eq!(start[1], end[1]);
    }
}
