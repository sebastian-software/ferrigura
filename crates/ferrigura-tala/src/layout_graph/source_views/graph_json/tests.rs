// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/{codec,representation}_test.go.

use std::collections::BTreeMap;

use super::{GraphArena, GraphJsonError, decode, encode, proof, wire};
use crate::layout_graph::source_views::{
    LongDistanceNeighborRequirements, SourceEdgeStyle, SourceStyleScalar, TreeId,
};
use crate::limits::Cancellation;

mod validation;

const CONTEXT: Option<Cancellation<'static>> = Some(Cancellation::None);
const BASIC: &str = r#"{"nodes":[{"id":1},{"id":2},{"id":3}],"edges":[{"id":-1,"originalId":0,"from":1,"to":2},{"id":-2,"originalId":0,"from":2,"to":3}],"containers":{"0":[1,2,3]}}"#;

fn empty() -> GraphArena {
    proof::empty()
}

fn parse(data: &str) -> wire::Graph {
    serde_json::from_str(data).unwrap()
}

fn read(data: &str) -> GraphArena {
    let mut arena = empty();
    GraphArena::unmarshal_source_graph(data.as_bytes(), Some(&mut arena), CONTEXT).unwrap();
    arena
}

fn serialize(arena: &GraphArena) -> wire::Graph {
    encode::serialize(Some((arena, arena.root())), CONTEXT).unwrap()
}

fn marshal(arena: &GraphArena) -> Vec<u8> {
    GraphArena::marshal_source_graph(Some((arena, arena.root())), CONTEXT).unwrap()
}

fn deserialize(data: &wire::Graph) -> GraphArena {
    let mut arena = empty();
    decode::deserialize(Some(data), Some(&mut arena), CONTEXT).unwrap();
    arena
}

fn cloned(arena: &GraphArena) -> GraphArena {
    arena.clone_source_view(arena.root(), CONTEXT).unwrap()
}

fn wire_tree(node: i64, parent: i64) -> wire::Tree {
    wire::Tree {
        node: wire::Node {
            id: node,
            ..Default::default()
        },
        sentinel_edge: wire::Edge {
            id: node - 1,
            from: parent,
            to: node,
            ..Default::default()
        },
        children: Vec::new(),
        orientation: 0,
    }
}

fn tree_chain(depth: i64) -> wire::Graph {
    let mut root = wire_tree(depth + 1, depth);
    for id in (2..=depth).rev() {
        let mut parent = wire_tree(id, id - 1);
        parent.children.push(root);
        root = parent;
    }
    wire::Graph {
        nodes: vec![wire::Node {
            id: 1,
            ..Default::default()
        }],
        trees: BTreeMap::from([(1, vec![root])]),
        ..Default::default()
    }
}

fn empty_error<T>(result: Result<T, GraphJsonError>) -> String {
    match result {
        Ok(_) => panic!("expected a graph codec error"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn graph_json_preserves_arrowhead_label_endpoints() {
    let source = r#"{"nodes":[{"id":1},{"id":2}],"edges":[{"id":5,"from":1,"to":2,"reversedForLayout":true,"keepExplicit":true,"label":{"Text":"caption","Position":"UNLOCKED_MIDDLE","Width":20,"Height":10},"sourceArrowheadLabel":{"Text":"source","Position":"OUTSIDE_LEFT_TOP"},"targetArrowheadLabel":{"Text":"target","Position":"UNLOCKED_BOTTOM"}}]}"#;
    let first = read(source);
    let recorded = parse(std::str::from_utf8(&marshal(&first)).unwrap());
    let edge = &recorded.edges[0];
    assert_eq!(edge.source_arrowhead_label.as_ref().unwrap().text, "source");
    assert_eq!(edge.target_arrowhead_label.as_ref().unwrap().text, "target");
    let second = deserialize(&recorded);
    assert!(second.ordered_graph.edges[0].reversed_for_layout);
    assert!(second.sequence_edge_facts[&0].keep_explicit);
    let labels = &second.edge_route_metadata[&0].endpoint_text;
    assert_eq!(labels, &[Some("source".into()), Some("target".into())]);
    assert_eq!(
        second.edge_labels[&0].anchor,
        Some(crate::route_output::Anchor::UnlockedMiddle)
    );
    assert_eq!(marshal(&second), marshal(&first));
}

#[test]
fn graph_json_omits_long_distance_neighbor_requirements() {
    let mut arena = read(BASIC);
    let baseline = marshal(&arena);
    arena.node_state[0].long_distance_neighbors.insert(
        1,
        LongDistanceNeighborRequirements {
            edge_count: 300,
            max_width: 5000,
            max_height: 6000,
        },
    );
    assert_eq!(marshal(&arena), baseline);
    let restored = read(std::str::from_utf8(&baseline).unwrap());
    assert!(
        restored
            .node_state
            .iter()
            .all(|node| node.long_distance_neighbors.is_empty())
    );
}

#[test]
fn deserialize_allows_one_top_level_record_and_one_tree_owner() {
    let source = r#"{"nodes":[{"id":1},{"id":2}],"edges":[{"id":3,"from":1,"to":2}],"trees":{"1":[{"Node":{"id":2},"SentinelEdge":{"id":3,"from":1,"to":2}}]}}"#;
    let graph = read(source);
    let root = graph.root();
    let index = graph.node_to_tree(root).unwrap();
    assert_eq!(index.len(), 1);
    let node = graph.view(root).nodes[1];
    assert_eq!(graph.tree_records[index[&node].0].node, node);
    assert_eq!(
        graph.tree_records[index[&node].0].sentinel_edge,
        Some(graph.view(root).edges[0])
    );
}

#[test]
fn deserialize_reads_synthetic_unset_edge_id() {
    let graph =
        read(r#"{"nodes":[{"id":1},{"id":2}],"edges":[{"id":-1,"originalId":0,"from":1,"to":2}]}"#);
    assert_eq!(graph.view(graph.root()).edges, vec![0]);
    assert_eq!(graph.ordered_graph.edges[0].id, 0);
}

#[test]
fn serialize_emits_shared_hierarchy_once() {
    let graph = read(r#"{"nodes":[{"id":1},{"id":2}],"hierarchies":[{"Levels":{"1":0,"2":1}}]}"#);
    let fixture = serialize(&graph);
    assert_eq!(fixture.hierarchies.len(), 1);
    assert_eq!(
        fixture.hierarchies[0].levels,
        BTreeMap::from([(1, 0), (2, 1)])
    );
    let copy = cloned(&graph);
    assert!(copy.node_state[0].hierarchy.is_some());
    assert_eq!(copy.node_state[0].hierarchy, copy.node_state[1].hierarchy);
}

#[test]
fn graph_copy_allows_unset_edge_ids() {
    let copy = cloned(&read(BASIC));
    assert_eq!(copy.view(copy.root()).edges.len(), 2);
    assert!(copy.ordered_graph.edges.iter().all(|edge| edge.id == 0));
}

fn verify_group_synthetic_reference(is_sequence: bool) {
    let group = if is_sequence { "sequences" } else { "clusters" };
    let vessels = if is_sequence {
        "sequenceVessels"
    } else {
        "clusterVessels"
    };
    let mut fixture: serde_json::Value = serde_json::from_str(BASIC).unwrap();
    fixture[group] = serde_json::json!({"9": {"Nodes":[1,2],"EdgeAbductions":[{"Edge":-1,"OriginallyFromNode":1,"OriginallyToNode":2,"CurrentFromNode":9,"CurrentToNode":2}]}});
    fixture[vessels] = serde_json::json!({"9":{"id":9}});
    let graph = read(&fixture.to_string());
    let serialized = serialize(&graph);
    let [first, second] = serialized.edges.as_slice() else {
        panic!("two unset edges")
    };
    assert!(first.id < 0 && second.id < 0);
    assert_eq!(first.original_id, Some(0));
    assert_eq!(second.original_id, Some(0));
    assert_ne!(first.id, second.id);
    let abductions = if is_sequence {
        &serialized.sequences[&9].edge_abductions
    } else {
        &serialized.clusters[&9].edge_abductions
    };
    assert_eq!(abductions[0].edge, first.id);
    let copy = cloned(&graph);
    let abductions = if is_sequence {
        &copy.sequence_records[0].abductions
    } else {
        &copy.cluster_records[0].abductions
    };
    assert_eq!(abductions.len(), 1);
    assert_eq!(abductions[0].edge, copy.view(copy.root()).edges[0]);
    assert!(copy.ordered_graph.edges.iter().all(|edge| edge.id == 0));
}

#[test]
fn graph_copy_preserves_unset_edge_sequence_abduction_reference() {
    verify_group_synthetic_reference(true);
}

#[test]
fn graph_copy_preserves_unset_edge_cluster_abduction_reference() {
    verify_group_synthetic_reference(false);
}

#[test]
fn graph_copy_preserves_unset_tree_sentinel_reference() {
    let graph = read(
        r#"{"nodes":[{"id":1},{"id":2},{"id":3}],"edges":[{"id":-1,"originalId":0,"from":1,"to":2},{"id":-2,"originalId":0,"from":1,"to":3}],"trees":{"1":[{"Node":{"id":2},"SentinelEdge":{"id":-1,"originalId":0,"from":1,"to":2}}]}}"#,
    );
    let fixture = serialize(&graph);
    assert_ne!(fixture.edges[0].id, fixture.edges[1].id);
    let [first] = fixture.trees[&1].as_slice() else {
        panic!("one root")
    };
    assert_eq!(first.sentinel_edge.id, fixture.edges[0].id);
    assert!(first.sentinel_edge.id < 0);
    let copy = cloned(&graph);
    let tree_id = copy.trees(copy.root())[&Some(0)][0];
    let sentinel = copy.tree_records[tree_id.0].sentinel_edge.unwrap();
    assert_eq!(sentinel, copy.view(copy.root()).edges[0]);
    assert!(copy.ordered_graph.edges.iter().all(|edge| edge.id == 0));
}

#[test]
fn step_paint_is_owned_across_codec_and_clone() {
    let original = read(
        r#"{"nodes":[{"id":1,"width":120,"height":65,"stepPaint":{"order":2,"zIndex":1,"opaque":true}}]}"#,
    );
    let mut fixture = serialize(&original);
    let mut restored = deserialize(&fixture);
    let mut copy = cloned(&original);
    for arena in [&mut restored, &mut copy] {
        let mut paint = arena.node_state[0].step_paint.unwrap();
        assert_eq!((paint.order, paint.z_index, paint.opaque), (2, 1, true));
        paint.order = 14;
        arena.node_state[0].step_paint = Some(paint);
    }
    fixture.nodes[0].step_paint.as_mut().unwrap().z_index = 7;
    let paint = original.node_state[0].step_paint.unwrap();
    assert_eq!((paint.order, paint.z_index, paint.opaque), (2, 1, true));
    assert_eq!(restored.node_state[0].step_paint.unwrap().z_index, 1);
}

const STYLE_FIELDS: [&str; 20] = [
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

fn all_style_fields() -> serde_json::Value {
    serde_json::Value::Object(
        STYLE_FIELDS
            .into_iter()
            .map(|field| (field.into(), serde_json::json!({"value":field})))
            .collect(),
    )
}

#[test]
fn serialized_style_json_schema_matches_runtime_style() {
    let value = all_style_fields();
    let style: SourceEdgeStyle = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(style).unwrap(), value);
    assert_eq!(
        serde_json::to_value(SourceEdgeStyle::default()).unwrap(),
        serde_json::json!({})
    );
    assert!(serde_json::from_str::<SourceEdgeStyle>(r#"{"obsolete":{"value":"x"}}"#).is_err());
    assert!(serde_json::from_str::<SourceEdgeStyle>(r#"{"stroke":"blue"}"#).is_err());
}

#[test]
fn style_conversion_covers_every_serialized_field() {
    let mut fixture = parse(BASIC);
    fixture.edges[0].style = serde_json::from_value(all_style_fields()).unwrap();
    let mut arena = deserialize(&fixture);
    assert_eq!(serialize(&arena).edges[0].style, fixture.edges[0].style);
    let copy = cloned(&arena);
    arena
        .edge_route_metadata
        .get_mut(&0)
        .unwrap()
        .appearance
        .stroke = Some("changed".into());
    let change = serialize(&arena);
    assert_eq!(
        fixture.edges[0].style.stroke.as_ref().unwrap().value,
        "stroke"
    );
    assert_eq!(serialize(&copy).edges[0].style, fixture.edges[0].style);
    assert_eq!(
        change.edges[0].style.stroke.as_ref().unwrap().value,
        "changed"
    );
}

#[test]
fn serialize_clones_style_state() {
    let mut graph = read(BASIC);
    graph
        .edge_route_metadata
        .get_mut(&0)
        .unwrap()
        .appearance
        .stroke = Some("blue".into());
    let mut serialized = serialize(&graph);
    let stroke = serialized.edges[0].style.stroke.as_mut().unwrap();
    assert_eq!(stroke.value, "blue");
    stroke.value = "red".into();
    assert_eq!(
        graph.edge_route_metadata[&0].appearance.stroke.as_deref(),
        Some("blue")
    );
}

#[test]
fn serialized_style_equality_compares_values() {
    let left: SourceEdgeStyle = serde_json::from_str(r#"{"stroke":{"value":"blue"}}"#).unwrap();
    let mut right: SourceEdgeStyle =
        serde_json::from_str(r#"{"stroke":{"value":"blue"}}"#).unwrap();
    assert_eq!(left, right);
    right.stroke.as_mut().unwrap().value = "red".into();
    assert_ne!(left, right);
}

#[test]
fn source_edge_routing_styles_classify_every_owned_scalar() {
    let value = || {
        Some(SourceStyleScalar {
            value: "field".into(),
        })
    };
    // Keep the classification exhaustive when the owned wire schema changes.
    let all_fields = SourceEdgeStyle {
        opacity: value(),
        stroke: value(),
        fill: value(),
        fill_pattern: value(),
        stroke_width: value(),
        stroke_dash: value(),
        border_radius: value(),
        shadow: value(),
        three_dee: value(),
        multiple: value(),
        font: value(),
        font_size: value(),
        font_color: value(),
        animated: value(),
        bold: value(),
        italic: value(),
        underline: value(),
        filled: value(),
        double_border: value(),
        text_transform: value(),
    };
    let fields = serde_json::to_value(all_fields).unwrap();
    assert_eq!(fields.as_object().unwrap().len(), STYLE_FIELDS.len());
    for field in STYLE_FIELDS {
        let left = serde_json::json!({field: {"value": "left"}});
        let mut input = parse(BASIC);
        input.edges[0].style = serde_json::from_value(left.clone()).unwrap();
        input.edges[1].style =
            serde_json::from_value(serde_json::json!({field: {"value": "right"}})).unwrap();
        let different = deserialize(&input).source_edge_styles_equivalent(0, 1);
        let affects_routing = matches!(
            field,
            "opacity" | "stroke" | "strokeWidth" | "strokeDash" | "animated"
        );
        assert_eq!(different, !affects_routing, "{field}");

        input.edges[1].style = serde_json::from_value(left).unwrap();
        let same = deserialize(&input).source_edge_styles_equivalent(0, 1);
        assert!(same, "{field}");
        println!(
            "TALA_LAYOUTGRAPH_EDGE_STATE {}",
            serde_json::json!([field, [different, same]])
        );
    }
}

#[test]
fn source_node_and_edge_ids_have_architecture_independent_width() {
    let mut input = parse(BASIC);
    let node_id = (1_i64 << 40) + 1;
    let edge_id = -(1_i64 << 40) + 1;
    input.nodes[0].id = node_id;
    input.containers.get_mut(&0).unwrap()[0] = node_id;
    input.edges[0].from = node_id;
    input.edges[0].id = edge_id;
    input.edges[0].original_id = None;

    let arena = cloned(&deserialize(&input));
    let node = &arena.ordered_graph.nodes[0];
    let edge = &arena.ordered_graph.edges[0];
    assert_eq!((node.id, edge.id), (node_id, edge_id));
    let widths = [size_of_val(&node.id), size_of_val(&edge.id)];
    assert_eq!(widths, [8, 8]);
    println!(
        "TALA_LAYOUTGRAPH_EDGE_STATE {}",
        serde_json::json!(["entity ID width", widths])
    );
}
