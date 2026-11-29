// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, internal/routing/ovg_test.go.

use super::flat_search::{FlatSearch, Flavor, OrdinaryEdge, Weights};
use super::search::SearchScratch;
use super::*;
use crate::layout_graph::Appearance;

fn node(id: usize, [x, y, width, height]: [f64; 4]) -> NodeGeometry {
    NodeGeometry {
        id: id.to_string(),
        x,
        y,
        width,
        height,
    }
}

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn touching_rectangles_canonicalize_ports_with_directions_for_both_owners() {
    let nodes = [
        node(1, [0.0, 0.0, 100.0, 100.0]),
        node(2, [100.0, 0.0, 100.0, 100.0]),
    ];
    let edges = [[0, 1]];
    let graph = rectangular_linked_visibility(&nodes, &edges).unwrap();
    for (owner, ports) in graph.ports_by_node.iter().enumerate() {
        for &port in ports {
            assert!(graph.vertices[port].owners.iter().any(|p| p.node == owner));
        }
    }
    let [left, right] = graph.ports_by_node.as_slice() else {
        unreachable!();
    };
    let mut count = 0;
    for &left in left {
        for &right in right {
            if graph.vertices[left].point != graph.vertices[right].point {
                continue;
            }
            count += 1;
            assert_eq!(left, right);
            let owners = &graph.vertices[left].owners;
            assert!(owners.iter().any(|p| p.node == 0 && p.sides & 8 != 0));
            assert!(owners.iter().any(|p| p.node == 1 && p.sides & 2 != 0));
        }
    }
    assert!(count > 0);
    let weights = Weights::from_graph(&nodes, &edges).unwrap();
    let search = FlatSearch::new(&graph, &nodes, &[None, None], weights).unwrap();
    let route = search
        .find_first(
            &mut SearchScratch::default(),
            [0, 1],
            &mut usize::MAX.clone(),
        )
        .unwrap()
        .unwrap();
    assert!(route.vertices.len() >= 3);
    assert_eq!(route.vertices.first(), graph.centers_by_node.first());
    assert_eq!(route.vertices.last(), graph.centers_by_node.last());
}

#[test]
fn one_by_one_node_keeps_four_port_roles_and_routes_directly_above() {
    let nodes = [
        node(1, [100.0, 100.0, 1.0, 1.0]),
        node(2, [90.0, 0.0, 20.0, 20.0]),
    ];
    let edge = OrdinaryEdge {
        owners: [0, 1],
        arrowheads: [String::new(), String::new()],
        appearance: Appearance::default(),
        invisible: false,
    };
    let seed = rectangular_visibility_seed(&nodes).unwrap();
    for side in [1, 2, 4, 8] {
        assert!(seed.ports_by_node[0].iter().any(|&port| {
            seed.vertices[port]
                .owners
                .iter()
                .any(|p| p.node == 0 && p.sides & side != 0)
        }));
    }
    let graph = rectangular_linked_visibility(&nodes, &[[0, 1]]).unwrap();
    let weights = Weights::from_graph(&nodes, &[[0, 1]]).unwrap();
    let search = FlatSearch::new(&graph, &nodes, &[None, None], weights).unwrap();
    let mut work = usize::MAX;
    let routes = search
        .route_flavor(Flavor::Default, &[1, 2], &[edge], &mut work)
        .unwrap()
        .unwrap();
    assert_eq!(
        search.route_points_in_input_order(&routes).unwrap(),
        [vec![point(100.0, 100.0), point(100.0, 20.0)]]
    );
}

#[test]
fn visibility_port_insertion_reuses_the_first_exact_coordinate() {
    let mut vertices = Vec::new();
    let mut occupied = HashSet::new();
    append_unowned(&mut vertices, &mut occupied, point(42.0, 23.0));
    append_unowned(&mut vertices, &mut occupied, point(42.0, 23.0));
    assert_eq!(vertices.len(), 1);
    assert_eq!(vertices[0].point, point(42.0, 23.0));
}

fn free_graph(points: &[Point], links: Vec<[usize; 2]>) -> LinkedVisibility {
    let mut vertices = Vec::new();
    let mut occupied = HashSet::new();
    for &point in points {
        append_unowned(&mut vertices, &mut occupied, point);
    }
    let near_port_owners = vec![Vec::new(); vertices.len()];
    LinkedVisibility {
        vertices,
        ports_by_node: Vec::new(),
        centers_by_node: Vec::new(),
        links,
        tunnel_link_count: 0,
        near_port_owners,
    }
}

#[test]
fn visibility_json_preserves_the_authored_cycle() {
    let graph = free_graph(
        &[
            point(10.0, 10.0),
            point(10.0, 15.0),
            point(10.0, 20.0),
            point(15.0, 10.0),
            point(20.0, 10.0),
            point(20.0, 20.0),
        ],
        vec![[0, 1], [0, 3], [1, 2], [3, 4], [4, 5], [2, 5]],
    );
    let encoded = serde_json::to_string(&graph).unwrap();
    let decoded: LinkedVisibility = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, graph);
}

#[test]
fn visibility_json_preserves_distinct_fractional_coordinates_in_one_integer_bucket() {
    let graph = free_graph(&[point(0.1, 0.0), point(0.9, 0.0)], vec![[0, 1]]);
    let encoded = serde_json::to_string(&graph).unwrap();
    let decoded: LinkedVisibility = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.vertices.len(), 2);
    assert_eq!(decoded.links.len(), 1);
    assert_eq!(decoded.vertices[0].point, point(0.1, 0.0));
    assert_eq!(decoded.vertices[1].point, point(0.9, 0.0));
    assert_ne!(decoded.links[0][0], decoded.links[0][1]);
    assert_eq!(decoded, graph);
}

#[test]
fn visibility_link_resolves_the_other_endpoint_from_either_node() {
    let graph = free_graph(&[point(0.0, 0.0), point(1.0, 1.0)], vec![[0, 1]]);
    let adjacent = super::slingshot::VisibilityAdjacency::new(&graph).unwrap();
    assert_eq!(adjacent.incidents(0).len(), 1);
    assert_eq!(adjacent.incidents(1).len(), 1);
    assert_eq!(adjacent.incidents(0)[0].neighbor, 1);
    assert_eq!(adjacent.incidents(1)[0].neighbor, 0);
    assert_eq!(adjacent.incidents(0)[0].link, adjacent.incidents(1)[0].link);
}
