// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/transaction_test.go.

use serde_json::{Value, json};

use super::*;
use crate::{Edge, Graph, Node, layout_graph::LayoutGraph, ovg_seed::D2ShapeKind};

fn arena(objects: &[AuthoredObjectConstraints], count: usize) -> GraphArena {
    let graph = Graph {
        direction: None,
        nodes: objects
            .iter()
            .map(|object| Node {
                id: object.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".to_owned(),
                width: 100.0,
                height: 60.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: (0..count)
            .map(|slot| Edge {
                id: slot.to_string(),
                source: objects[0].id.clone(),
                target: objects[1].id.clone(),
                source_arrow: false,
                target_arrow: true,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph).unwrap());
    arena
        .apply_source_object_constraints(objects, true, Cancellation::None)
        .unwrap();
    arena
}

fn objects(shapes: [Option<&str>; 2]) -> Vec<AuthoredObjectConstraints> {
    ["a", "b"]
        .into_iter()
        .zip(shapes)
        .zip([10, 250])
        .map(|((id, shape), x)| {
            serde_json::from_value(json!({
                "id": id,
                "geometry": {
                    "size": [100, 60],
                    "topLeft": [x, 20],
                    "textFontSize": 16,
                    "shape": shape
                }
            }))
            .unwrap()
        })
        .collect()
}

fn directed_edge(style: Value) -> AuthoredEdge {
    serde_json::from_value(json!({
        "from": {"kind": "object", "slot": 0},
        "to": {"kind": "object", "slot": 1},
        "arrows": [false, true],
        "route": [[110, 50], [250, 50]],
        "style": style
    }))
    .unwrap()
}

fn lifeline(destination: &str) -> AuthoredEdge {
    serde_json::from_value(json!({
        "from": {"kind": "object", "slot": 0},
        "to": {"kind": "detached", "id": destination},
        "route": [[60, 80], [60, 180]]
    }))
    .unwrap()
}

#[test]
fn authored_translation_owns_the_full_edge_style() {
    let objects = objects([None, None]);
    let edge = directed_edge(json!({"stroke": "blue"}));
    let mut arena = arena(&objects, 1);
    arena
        .bind_source_authored_edges(
            &objects,
            std::slice::from_ref(&edge),
            &[Some(0)],
            true,
            Cancellation::None,
        )
        .unwrap();

    let style = arena.source_edge_style_mut(0);
    assert_eq!(style.stroke.as_ref().unwrap().value, "blue");
    style.stroke.as_mut().unwrap().value = "red".to_owned();
    assert_eq!(
        edge.style.to_source_edge_style().stroke.unwrap().value,
        "blue"
    );
}

#[test]
fn authored_style_clone_covers_every_d2_style_scalar() {
    let fields = [
        "opacity",
        "stroke",
        "fill",
        "fillPattern",
        "strokeWidth",
        "strokeDash",
        "borderRadius",
        "shadow",
        "3d",
        "multiple",
        "font",
        "fontSize",
        "fontColor",
        "animated",
        "bold",
        "italic",
        "underline",
        "filled",
        "doubleBorder",
        "textTransform",
    ];
    let authored = Value::Object(
        fields
            .iter()
            .map(|&field| (field.to_owned(), json!(field)))
            .collect(),
    );
    let style: AuthoredStyle = serde_json::from_value(authored).unwrap();
    let mut copy = style.to_source_edge_style();
    let expected = Value::Object(
        fields
            .iter()
            .map(|&field| (field.to_owned(), json!({"value": field})))
            .collect(),
    );
    assert_eq!(serde_json::to_value(&copy).unwrap(), expected);

    copy.text_transform.as_mut().unwrap().value = "different".to_owned();
    assert_eq!(
        serde_json::to_value(style.to_source_edge_style()).unwrap(),
        expected
    );
}

#[test]
fn authored_translation_owns_dsl_shape_conversion() {
    let objects = objects([Some("HIERARCHY"), Some("hexagon")]);
    let arena = arena(&objects, 0);
    assert!(arena.node_state[0].force_hierarchy);
    assert_eq!(arena.source_shape_kind(0), D2ShapeKind::Square);
    assert!(!arena.node_state[1].force_hierarchy);
    assert_eq!(arena.source_shape_kind(1), D2ShapeKind::Hexagon);
}

#[test]
fn authored_translation_keeps_the_input_lifeline_endpoint_and_route() {
    let objects = objects([None, None]);
    let edges = [
        directed_edge(json!({})),
        lifeline("a-lifeline-end-2251863791"),
    ];
    let original = edges[1].source_route_state();
    let storage = edges[1].route.as_ptr();
    let mut arena = arena(&objects, 2);
    arena
        .bind_source_authored_edges(
            &objects,
            &edges,
            &[Some(0), Some(1)],
            true,
            Cancellation::None,
        )
        .unwrap();
    assert_eq!(edges[1].source_route_state(), original);
    assert_eq!(edges[1].route.as_ptr(), storage);
    assert_eq!(
        arena.ordered_graph.edges[1].from,
        arena.ordered_graph.edges[1].to
    );
}

#[test]
fn authored_translation_accepts_only_the_canonical_unsigned_lifeline_id() {
    let objects = objects([None, None]);
    let mut arena = arena(&objects, 2);
    let ordinary = || directed_edge(json!({}));
    let attached = arena
        .bind_source_authored_edges(
            &objects,
            &[ordinary(), lifeline("a-lifeline-end-2251863791")],
            &[Some(0), Some(1)],
            true,
            Cancellation::None,
        )
        .unwrap();
    assert_eq!(attached[0].actor_slot, arena.ordered_graph.edges[1].from);
    let signed = arena.bind_source_authored_edges(
        &objects,
        &[ordinary(), lifeline("a-lifeline-end--2043103505")],
        &[Some(0), Some(1)],
        true,
        Cancellation::None,
    );
    assert_eq!(
        signed.err(),
        Some(AuthoredEdgeError::DestinationOutsideTree)
    );
}

#[test]
fn authored_step_connectors_retain_explicit_style_and_opacity() {
    let objects = objects([Some("step"), Some("step")]);
    let edge = directed_edge(json!({"stroke": "transparent", "opacity": "0.00"}));
    let mut arena = arena(&objects, 1);
    arena
        .bind_source_authored_edges(&objects, &[edge], &[Some(0)], true, Cancellation::None)
        .unwrap();

    assert!(arena.node_state.iter().all(|node| node.is_sequence_step));
    let facts = arena.sequence_edge_facts[&0];
    assert!(facts.invisible && facts.styled);
    let record = &arena.ordered_graph.edges[0];
    assert_eq!([record.min_width, record.min_height], [0.0; 2]);
    assert_eq!(
        arena
            .source_edge_style_mut(0)
            .opacity
            .as_ref()
            .unwrap()
            .value,
        "0.00",
    );
}
