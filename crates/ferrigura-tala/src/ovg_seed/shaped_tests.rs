// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::ovg_seed::flat_search::{FlatSearch, Weights};
use crate::ovg_seed::search::SearchScratch;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    nodes: Vec<NodeGeometry>,
    shapes: Vec<String>,
    edges: Vec<[usize; 2]>,
    vertex_count: usize,
    link_count: usize,
    tunnel_link_count: usize,
    graph_fingerprint: u64,
    routes: Vec<ExpectedRoute>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedRoute {
    arm64_cost_bits: u64,
    amd64_cost_bits: u64,
    points: Vec<Point>,
}

#[derive(Deserialize)]
struct LiveCapture {
    #[serde(flatten)]
    graph: LinkedVisibility,
    routes: Vec<LiveRoute>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct LiveRoute {
    cost_bits: u64,
    points: Vec<Point>,
}

fn port_shape(name: &str) -> PortShape {
    match name {
        "Square" => PortShape::Square,
        "Diamond" => PortShape::Diamond,
        "Hexagon" => PortShape::Hexagon,
        "Oval" => PortShape::Oval,
        "Cylinder" => PortShape::Cylinder,
        "Circle" => PortShape::Circle,
        "Step" => PortShape::Step,
        "Table0" => PortShape::Table(0),
        "Table4" => PortShape::Table(4),
        _ => panic!("unrecognized shape {name}"),
    }
}

#[test]
fn positioned_shaped_ovg_matches_pinned_go_links_and_weighted_routes() {
    check_positioned_visibility(
        include_str!("shaped_positions.json"),
        "TALA_TEST_SHAPED_OVG_ORACLE",
    );
}

#[test]
fn positioned_tables_match_pinned_go_visibility_tunnels_and_search() {
    check_positioned_visibility(
        include_str!("table_positions.json"),
        "TALA_TEST_TABLE_OVG_ORACLE",
    );
}

fn check_positioned_visibility(fixture: &str, live_variable: &str) {
    let input: Fixture = serde_json::from_str(fixture).unwrap();
    let shapes: Vec<_> = input.shapes.iter().map(|shape| port_shape(shape)).collect();
    let graph = linked_visibility_with_port_shapes(&input.nodes, &input.edges, 0, &shapes).unwrap();
    let weights = Weights::from_graph(&input.nodes, &input.edges).unwrap();
    let node_labels = vec![None; input.nodes.len()];
    let search =
        FlatSearch::new_with_port_shapes(&graph, &input.nodes, 0, &node_labels, weights, &shapes)
            .unwrap();
    let mut scratch = SearchScratch::default();
    let mut work = usize::MAX;
    let routes: Vec<_> = input
        .edges
        .iter()
        .map(|&edge| {
            let route = search
                .find_first(&mut scratch, edge, &mut work)
                .unwrap()
                .unwrap();
            LiveRoute {
                cost_bits: route.cost.to_bits(),
                points: route
                    .vertices
                    .into_iter()
                    .map(|v| graph.vertices[v].point)
                    .collect(),
            }
        })
        .collect();

    assert_eq!(graph.vertices.len(), input.vertex_count);
    assert_eq!(graph.links.len(), input.link_count);
    assert_eq!(graph.tunnel_link_count, input.tunnel_link_count);
    let graph = canonical_graph(&graph);
    let fingerprint = graph
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    assert_eq!(fingerprint, input.graph_fingerprint);
    for (actual, expected) in routes.iter().zip(input.routes) {
        let expected_cost_bits = if cfg!(target_arch = "aarch64") {
            expected.arm64_cost_bits
        } else {
            expected.amd64_cost_bits
        };
        assert_eq!(actual.points, expected.points);
        assert_eq!(actual.cost_bits, expected_cost_bits);
    }

    if let Ok(source) = std::env::var(live_variable) {
        let live: LiveCapture = serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
        assert_eq!(graph, canonical_graph(&live.graph));
        assert_eq!(routes, live.routes);
    }
}

// Go enumerates boundary vertices through maps. Link insertion and port
// order are stable when expressed in terms of each vertex's identity.
fn canonical_graph(graph: &LinkedVisibility) -> Vec<u64> {
    let mut center_owner = vec![0; graph.vertices.len()];
    for (owner, &center) in graph.centers_by_node.iter().enumerate() {
        center_owner[center] = owner + 1;
    }
    let identities: Vec<_> = graph
        .vertices
        .iter()
        .zip(center_owner)
        .map(|(vertex, center)| {
            let mut owners: Vec<_> = vertex
                .owners
                .iter()
                .map(|owner| (owner.node as u64, owner.sides, owner.center))
                .collect();
            owners.sort_unstable();
            (point_key(vertex.point), center, owners)
        })
        .collect();
    let mut order: Vec<_> = (0..identities.len()).collect();
    order.sort_unstable_by_key(|&index| &identities[index]);
    assert!(
        order
            .windows(2)
            .all(|pair| identities[pair[0]] != identities[pair[1]])
    );
    let mut canonical_ids = vec![0; order.len()];
    let mut vertices = Vec::new();
    for (canonical, original) in order.into_iter().enumerate() {
        canonical_ids[original] = canonical as u64;
        let ((x, y), center, owners) = &identities[original];
        vertices.extend([*x, *y, *center as u64, owners.len() as u64]);
        for &(node, sides, center) in owners {
            vertices.extend([node, u64::from(sides), u64::from(center)]);
        }
        let mut nearby: Vec<_> = graph.near_port_owners[original]
            .iter()
            .map(|&owner| owner as u64)
            .collect();
        nearby.sort_unstable();
        vertices.push(nearby.len() as u64);
        vertices.extend(nearby);
    }

    let mut ports = Vec::new();
    for slots in &graph.ports_by_node {
        ports.push(slots.len() as u64);
        ports.extend(slots.iter().map(|&index| canonical_ids[index]));
    }

    let mut result = Vec::new();
    result.push(vertices.len() as u64);
    result.extend(vertices);
    result.push(ports.len() as u64);
    result.extend(ports);
    result.push(graph.centers_by_node.len() as u64);
    result.extend(
        graph
            .centers_by_node
            .iter()
            .map(|&index| canonical_ids[index]),
    );
    result.push((2 * graph.links.len()) as u64);
    result.extend(
        graph
            .links
            .iter()
            .flatten()
            .map(|&index| canonical_ids[index]),
    );
    result.push(graph.tunnel_link_count as u64);
    result
}

#[path = "shaped_routing_tests.rs"]
mod routing_tests;
