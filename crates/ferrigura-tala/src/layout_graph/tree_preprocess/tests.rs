use serde::Deserialize;
use serde_json::Value;

use crate::{Edge, Graph, Node};

use super::{EdgeDirection, LayoutGraph, Preprocessing, Shape, edge_direction};
use crate::layout_graph::pilot::tree_preprocess_checkpoint;

#[derive(Deserialize)]
struct Fixture {
    name: String,
    input: Graph,
    expected: Value,
}

#[test]
fn measured_tree_rewrites_and_hierarchy_inputs_match_pinned_go() {
    let fixtures: Vec<Fixture> = serde_json::from_str(include_str!("fixtures.json")).unwrap();
    assert_eq!(fixtures.len(), 3);
    for Fixture {
        name,
        input,
        expected,
    } in fixtures
    {
        let actual = serde_json::to_value(tree_preprocess_checkpoint(&input).unwrap()).unwrap();
        assert_eq!(actual, expected, "{name}");
    }
}

#[test]
fn extract_directed_pair() {
    let authored = directed_line(2);
    let mut stage = Preprocessing::new(&authored);
    stage.extract(0).unwrap();
    assert_eq!(stage.state.nodes, [0]);
    assert!(stage.state.edges.is_empty());
    assert_eq!(stage.state.tree_roots, [vec![1], vec![]]);
    assert_eq!(stage.state.members[1].sentinel_edge, Some(0));
    assert!(stage.state.members[1].children.is_empty());
}

#[test]
fn extract_line_graph() {
    let authored = directed_line(3);
    let mut stage = Preprocessing::new(&authored);
    stage.extract(0).unwrap();
    assert_eq!(stage.state.nodes, [0]);
    assert!(stage.state.edges.is_empty());
    assert_eq!(stage.state.tree_roots, [vec![1], vec![], vec![]]);
    assert_eq!(stage.state.members[1].children, [2]);
    assert_eq!(stage.state.members[1].sentinel_edge, Some(0));
    assert_eq!(stage.state.members[2].sentinel_edge, Some(1));
}

fn directed_line(size: usize) -> LayoutGraph {
    let edges: Vec<_> = (0..size - 1).map(|index| (index, index + 1)).collect();
    make_tree_graph(size, &edges, EdgeDirection::Outwards)
}

#[test]
fn tree_edge_direction_owns_policy() {
    let mut graph = make_tree_graph(2, &[(0, 1)], EdgeDirection::Undirected);
    let edge = &mut graph.edges[0];
    assert_eq!(edge_direction(0, edge), EdgeDirection::Undirected);
    edge.target_arrow = true;
    assert_eq!(edge_direction(0, edge), EdgeDirection::Outwards);
    assert_eq!(edge_direction(1, edge), EdgeDirection::Inwards);
    edge.source_arrow = true;
    assert_eq!(edge_direction(0, edge), EdgeDirection::Bidirectional);
}

const REPEATED_PAIR_TREE: [(usize, usize); 7] =
    [(0, 2), (2, 0), (2, 1), (3, 2), (5, 3), (4, 2), (4, 6)];

#[test]
fn extract_trees_directed() {
    let graph = make_tree_graph(7, &REPEATED_PAIR_TREE, EdgeDirection::Outwards);
    assert_extracted(&graph, &[0, 2], &[0, 1], &[(2, &[1, 3, 4])]);
}

#[test]
fn extract_trees_undirected() {
    let graph = make_tree_graph(7, &REPEATED_PAIR_TREE, EdgeDirection::Undirected);
    assert_extracted(&graph, &[0, 2], &[0, 1], &[(2, &[1, 3, 4])]);
}

#[test]
fn extract_trees_mixed() {
    let graph = mixed_tree_graph();
    assert_extracted(&graph, &[4, 5], &[4, 5], &[(4, &[0, 6, 7]), (5, &[9])]);
}

#[test]
fn extract_directed_graph_1() {
    let graph = make_tree_graph(
        6,
        &[(0, 3), (1, 4), (2, 3), (4, 3), (5, 4)],
        EdgeDirection::Outwards,
    );
    assert_extracted(&graph, &[3], &[], &[(3, &[0, 2, 4])]);
}

#[test]
fn extract_directed_graph_2() {
    let graph = make_tree_graph(
        6,
        &[(0, 3), (1, 4), (3, 2), (4, 3), (5, 4)],
        EdgeDirection::Outwards,
    );
    let actual = assert_extracted(&graph, &[2], &[], &[(2, &[3])]);
    assert_eq!(actual.capture(&graph).trees[0].members.len(), 5);
}

#[test]
fn extract_directed_graph_3() {
    let graph = make_tree_graph(7, &DIRECTED_TREE, EdgeDirection::Outwards);
    let actual = assert_extracted(&graph, &[2], &[], &[(2, &[3])]);
    assert_eq!(actual.capture(&graph).trees[0].members.len(), 6);
}

const DIRECTED_TREE: [(usize, usize); 6] = [(0, 1), (1, 4), (6, 5), (5, 4), (4, 3), (3, 2)];

#[test]
fn sql_table_keeps_its_connected_component_in_ordinary_placement() {
    let graph = make_tree_graph_with_tables(7, &DIRECTED_TREE, EdgeDirection::Outwards, &[3]);
    assert_eq!(graph.nodes[3].shape, Shape::Table);
    assert_extracted(&graph, &[0, 1, 2, 3, 4, 5, 6], &[0, 1, 2, 3, 4, 5], &[]);
}

#[test]
fn sql_table_does_not_keep_a_disconnected_tree_in_the_same_scope() {
    let mut edges = DIRECTED_TREE.to_vec();
    edges.push((7, 8));
    let graph = make_tree_graph_with_tables(9, &edges, EdgeDirection::Outwards, &[3]);
    assert_extracted(
        &graph,
        &[0, 1, 2, 3, 4, 5, 6, 7],
        &[0, 1, 2, 3, 4, 5],
        &[(7, &[8])],
    );
}

fn assert_extracted(
    graph: &LayoutGraph,
    retained_nodes: &[i64],
    retained_edges: &[i64],
    expected_roots: &[(i64, &[i64])],
) -> super::TreePreprocess {
    let detached = extract_root(graph);
    let capture = detached.capture(graph);
    let mut nodes = capture.nodes;
    nodes.sort_unstable();
    assert_eq!(nodes, retained_nodes);
    assert_eq!(capture.edges, retained_edges);
    assert_eq!(capture.trees.len(), expected_roots.len());
    for (mut tree, &(sentinel, roots)) in capture.trees.into_iter().zip(expected_roots) {
        tree.roots.sort_unstable();
        assert_eq!(tree.sentinel, sentinel);
        assert_eq!(tree.roots, roots);
    }
    detached
}

pub(in crate::layout_graph) fn extract_root(graph: &LayoutGraph) -> super::TreePreprocess {
    let mut stage = Preprocessing::new(graph);
    stage.extract(0).unwrap();
    stage.state
}

pub(in crate::layout_graph) fn mixed_tree_graph() -> LayoutGraph {
    let mut graph = make_tree_graph(
        16,
        &[
            (0, 1),
            (1, 2),
            (2, 3),
            (0, 4),
            (4, 5),
            (5, 4),
            (6, 4),
            (4, 7),
            (5, 9),
            (9, 10),
            (7, 8),
            (11, 6),
            (12, 6),
            (7, 13),
            (10, 14),
            (10, 15),
        ],
        EdgeDirection::Outwards,
    );
    for edge in &mut graph.edges[..6] {
        edge.source_arrow = true;
    }
    for index in [8, 9, 14, 15] {
        graph.edges[index].target_arrow = false;
    }
    graph
}

fn make_tree_graph(size: usize, edges: &[(usize, usize)], direction: EdgeDirection) -> LayoutGraph {
    make_tree_graph_with_tables(size, edges, direction, &[])
}

fn make_tree_graph_with_tables(
    size: usize,
    edges: &[(usize, usize)],
    direction: EdgeDirection,
    tables: &[usize],
) -> LayoutGraph {
    let graph = Graph {
        direction: None,
        nodes: (0..size)
            .map(|index| Node {
                id: format!("n{index}"),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: if tables.contains(&index) {
                    "sql_table"
                } else {
                    "rect"
                }
                .to_owned(),
                width: 100.0,
                height: 100.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .iter()
            .enumerate()
            .map(|(index, &(from, to))| Edge {
                id: format!("e{index}"),
                source: format!("n{from}"),
                target: format!("n{to}"),
                source_arrow: false,
                target_arrow: direction == EdgeDirection::Outwards,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let mut graph = LayoutGraph::translate(&graph).unwrap();
    for (id, node) in graph.nodes.iter_mut().enumerate() {
        node.id = i64::try_from(id).unwrap();
    }
    for (id, edge) in graph.edges.iter_mut().enumerate() {
        edge.id = i64::try_from(id).unwrap();
    }
    graph
}
