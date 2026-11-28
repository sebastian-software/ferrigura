// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use serde::Deserialize;

use super::{Grid, initialize, initialize_for_seed};
use crate::{Error, Graph};

#[derive(Deserialize)]
struct Fixture {
    name: String,
    graph: Graph,
    expected: Grid,
}

fn fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("fixtures.json")).expect("pinned Go initialization trace")
}

#[test]
fn ordinary_initializer_matches_pinned_cyclic_and_local_components() {
    // Each fixture traces seed 1 immediately after initializeNodes in
    // node_placement.go from a measured graph in tools/tala-pilot/captures.
    for Fixture {
        name,
        graph,
        expected,
    } in fixtures()
    {
        assert_eq!(initialize(&graph), Ok(expected), "{name}");
    }
}

#[test]
fn rejects_unprocessed_containers_and_disconnected_components() {
    let mut graph = fixtures().remove(0).graph;
    graph.nodes[0].is_group = true;
    assert_eq!(initialize(&graph), Err(Error::UnsupportedGraph));
    graph.nodes[0].is_group = false;
    graph.edges.clear();
    assert_eq!(initialize(&graph), Err(Error::UnsupportedGraph));
}

#[test]
fn implicit_direction_prefers_lower_right_only_for_directed_edges() {
    let mut edge = super::Neighbor {
        node: 1,
        authored_from_here: true,
        directed: true,
        incoming: false,
    };
    let cost = |edge, target| super::edge_cost(edge, (0, 0), target, None, true);
    assert!(cost(edge, (0, 1)) < cost(edge, (-1, 0)));
    edge.directed = false;
    assert_eq!(cost(edge, (0, 1)), cost(edge, (-1, 0)));
}

#[test]
fn initializes_the_undirected_two_node_graph() {
    let mut graph = fixtures().remove(0).graph;
    graph.direction = None;
    graph.nodes.truncate(2);
    for (node, width) in graph.nodes.iter_mut().zip([5.0, 2.0]) {
        node.width = width;
        node.height = 5.0;
    }
    graph.edges.truncate(1);
    let edge = &mut graph.edges[0];
    edge.source.clone_from(&graph.nodes[0].id);
    edge.target.clone_from(&graph.nodes[1].id);
    edge.source_arrow = false;
    edge.target_arrow = false;
    let grid = initialize(&graph).unwrap();
    assert_eq!(grid.cell_size, 10.0);
    assert_eq!(
        grid.nodes
            .iter()
            .map(|node| (node.x, node.y))
            .collect::<Vec<_>>(),
        [(2, 2), (1, 2)]
    );
}

#[test]
fn initializes_every_node_of_a_near_only_cycle() {
    let mut graph = fixtures().remove(0).graph;
    graph.direction = None;
    graph.nodes.truncate(3);
    for node in &mut graph.nodes {
        node.width = 10.0;
        node.height = 10.0;
    }
    graph.edges.clear();
    let nears = [vec![1, 2], vec![0, 2], vec![0, 1]];
    let grid = initialize_for_seed(&graph, &nears, 1).unwrap();
    assert_eq!(grid.cell_size, 10.0);
    assert_eq!(
        grid.nodes
            .iter()
            .map(|node| (node.x, node.y))
            .collect::<Vec<_>>(),
        [(3, 3), (0, 0), (-1, 0)]
    );
}

#[test]
fn even_seed_falls_back_to_ordinary_initialization_across_nears() {
    let mut graph = fixtures().remove(0).graph;
    graph.direction = None;
    graph.nodes.truncate(4);
    for node in &mut graph.nodes {
        node.width = 10.0;
        node.height = 10.0;
    }
    graph.edges.clear();
    let nears = [vec![1, 2], vec![0, 2], vec![0, 1, 3], vec![2]];
    let grid = initialize_for_seed(&graph, &nears, 2).unwrap();
    assert_eq!(grid, initialize_for_seed(&graph, &nears, 1).unwrap());
    assert_eq!(
        grid.nodes
            .iter()
            .map(|node| (node.x, node.y))
            .collect::<Vec<_>>(),
        [(4, 4), (1, 1), (0, 0), (-1, 0)]
    );
}
