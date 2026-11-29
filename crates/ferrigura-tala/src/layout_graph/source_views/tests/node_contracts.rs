// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node_test.go.

use serde_json::{Value, json};

use super::*;
use crate::layout_graph::AuthoredObjectConstraints;
use crate::node_shape::D2ShapeKind;

fn observe(name: &str, value: Value) {
    println!("TALA_NODE_CONTRACT {}", json!([name, value]));
}

#[test]
fn source_node_sort_preserves_short_slice_storage_and_nil_order() {
    let mut graph = arena(3, &[]);
    graph.ordered_graph.nodes[2].id = 99;
    for (name, mut backing, length) in [
        ("nil", None, 0),
        ("non-nil empty", Some(vec![None, None, None, Some(2)]), 0),
        ("singleton nil", Some(vec![None, Some(2)]), 1),
        ("singleton node", Some(vec![Some(0), Some(2)]), 1),
    ] {
        let previous = backing.clone();
        let capacity = backing.as_ref().map_or(0, Vec::capacity);
        let address = backing.as_ref().map(|row| row.as_ptr());
        let entries = backing.as_deref_mut().unwrap_or_default();
        graph.sort_source_nodes_by_id(&mut entries[..length]);
        assert_eq!(backing, previous);
        assert_eq!(backing.as_ref().map_or(0, Vec::capacity), capacity);
        assert_eq!(backing.as_ref().map(|row| row.as_ptr()), address);
        let first = (length == 1)
            .then(|| backing.as_ref().unwrap()[0])
            .flatten()
            .map(|slot| graph.ordered_graph.nodes[slot].id);
        let sentinel = backing
            .as_ref()
            .and_then(|row| row.last().copied().flatten())
            .map(|slot| graph.ordered_graph.nodes[slot].id);
        observe(
            name,
            json!([backing.is_none(), length, capacity, first, sentinel]),
        );
    }
    let mut nodes = [Some(1), None];
    graph.sort_source_nodes_by_id(&mut nodes);
    assert_eq!(nodes, [None, Some(1)]);
    observe(
        "two nodes",
        json!([null, graph.ordered_graph.nodes[nodes[1].unwrap()].id]),
    );
}

fn apply_measured_shape(graph: &mut GraphArena, raw: Value) {
    let object: AuthoredObjectConstraints = serde_json::from_value(json!({
        "id": "node0",
        "geometry": raw,
    }))
    .unwrap();
    graph
        .apply_source_object_constraints(&[object], false, Cancellation::None)
        .unwrap();
}

#[test]
fn source_node_num_columns_are_ignorable_outside_table_shapes() {
    let mut graph = arena(1, &[]);
    graph.set_source_shape_type(0, "");
    graph.set_source_num_columns(0, 5);
    let square_columns = graph.node_state[0].table_columns;
    assert_eq!(square_columns, 0);

    apply_measured_shape(
        &mut graph,
        json!({
            "size": [100.0, 100.0],
            "shape": "sql_table",
            "sqlColumns": 5,
            "textFontSize": 16,
        }),
    );
    assert_eq!(graph.source_shape_kind(0), D2ShapeKind::Table);
    let columns = graph.node_state[0].table_columns;
    assert_eq!(columns, 5);

    let encoded =
        GraphArena::marshal_source_graph(Some((&graph, graph.root())), Some(Cancellation::None))
            .unwrap();
    let mut decoded = arena(0, &[]);
    GraphArena::unmarshal_source_graph(&encoded, Some(&mut decoded), Some(Cancellation::None))
        .unwrap();
    assert_eq!(decoded.source_shape_kind(0), D2ShapeKind::Table);
    assert_eq!(decoded.node_state[0].table_columns, columns);
    observe("columns", json!([square_columns, columns]));
}

#[test]
fn source_unknown_shape_preserves_the_existing_shape_and_box() {
    let mut graph = arena(1, &[]);
    let node = &mut graph.ordered_graph.nodes[0];
    [node.width, node.height] = [100.0, 100.0];
    graph.set_source_shape_type(0, D2ShapeKind::Step.type_name());
    let before = graph.source_shape_kind(0);
    let original = &graph.ordered_graph.nodes[0].shape as *const _;
    graph.set_source_shape_type(0, "unsupported");
    apply_measured_shape(
        &mut graph,
        json!({
            "size": [100.0, 100.0],
            "shape": "unsupported",
            "textFontSize": 16,
        }),
    );
    let after = graph.source_shape_kind(0);
    let node = &graph.ordered_graph.nodes[0];
    assert_eq!(before, D2ShapeKind::Step);
    assert_eq!(after, before);
    assert_eq!([node.width, node.height], [100.0, 100.0]);
    assert_eq!(original, &node.shape as *const _);
    assert!(graph.node_state[0].is_sequence_step);
    observe(
        "unknown shape",
        json!([before.type_name(), after.type_name()]),
    );
}

#[test]
fn source_node_leaky_edges_follow_nested_container_membership() {
    let mut graph = arena(6, &[[0, 3], [3, 5]]);
    let root = graph.root();
    graph.containers_mut(root).clear();
    graph.view_mut(root).nodes.truncate(4);
    graph.view_mut(root).edges.truncate(1);
    for (slot, width) in [1000.0, 100.0, 10.0, 1.0, 10.0, 1.0]
        .into_iter()
        .enumerate()
    {
        [
            graph.ordered_graph.nodes[slot].width,
            graph.ordered_graph.nodes[slot].height,
        ] = [width, width];
    }
    graph.node_state[4].graph = None;
    graph.node_state[5].graph = None;
    graph.ordered_graph.nodes[3].incident_edges.truncate(1);
    graph.ordered_graph.nodes[5].incident_edges.clear();
    let mut install = |child: usize, parent: Option<usize>| {
        graph
            .containers_mut(root)
            .entry(parent)
            .or_default()
            .push(child);
        graph.ordered_graph.nodes[child].parent = parent;
        if let Some(parent) = parent {
            graph.ordered_graph.nodes[parent].children.push(child);
            graph.node_state[parent].is_container = true;
        }
    };
    for (node, parent) in [None, Some(0), Some(1), Some(2)].into_iter().enumerate() {
        install(node, parent);
    }

    let first = [0, 1, 2, 3].map(|node| graph.source_has_leaky_edge(node));
    assert_eq!(first, [false, true, true, false]);

    for (node, parent) in [(4, 1), (5, 4)] {
        graph.view_mut(root).nodes.push(node);
        graph.node_state[node].graph = Some(root);
        graph
            .containers_mut(root)
            .entry(Some(parent))
            .or_default()
            .push(node);
        graph.ordered_graph.nodes[node].parent = Some(parent);
        graph.ordered_graph.nodes[parent].children.push(node);
        graph.node_state[parent].is_container = true;
    }
    graph.view_mut(root).edges = vec![1];
    graph.ordered_graph.nodes[0].incident_edges.clear();
    graph.ordered_graph.nodes[3].incident_edges = vec![1];
    graph.ordered_graph.nodes[5].incident_edges = vec![1];

    let second = [2, 4, 1].map(|node| graph.source_has_leaky_edge(node));
    assert_eq!(second, [true, true, false]);
    observe("leaky edges", json!([first, second]));
}
