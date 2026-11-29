// SPDX-License-Identifier: MPL-2.0

use crate::balance::{PositionedBalanceEdge, PositionedBalanceNode, balance_positioned_routes};
use crate::layout_graph::Appearance;
use crate::ovg_seed::flat_search::{
    OrdinaryEdge, PositionedOutline, Rectangle, ShapeOutline, reorder_duplicate_routes, swap_ports,
    trace_shape_borders,
};
use crate::{Edge, EdgeGeometry, Graph, Layout, Node};

use super::*;

#[derive(Deserialize)]
struct ExpectedRoutes {
    raw: Vec<Vec<Point>>,
    balanced: Vec<Vec<Point>>,
    traced: Vec<Vec<Point>>,
}

#[derive(Deserialize)]
struct LiveCapture {
    stages: Vec<(String, Vec<Vec<Point>>)>,
}

struct Fixtures {
    live: Option<std::vec::IntoIter<(String, Vec<Vec<Point>>)>>,
}

impl Fixtures {
    fn new() -> Self {
        let live = std::env::var("TALA_TEST_SHAPED_ROUTING_ORACLE")
            .ok()
            .map(|source| {
                let capture: LiveCapture =
                    serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
                capture.stages.into_iter()
            });
        Self { live }
    }

    fn compare(&mut self, stage: &str, actual: &[Vec<Point>], expected: &[Vec<Point>]) {
        assert_eq!(actual, expected, "{stage}");
        if let Some(captures) = &mut self.live {
            let (name, paths) = captures.next().unwrap();
            assert_eq!(name, stage);
            assert_eq!(actual, paths, "{stage}");
        }
    }
}

#[test]
fn positioned_shaped_routing_matches_go_at_every_ordinary_route_stage() {
    let fixture: Fixture = serde_json::from_str(include_str!("shaped_positions.json")).unwrap();
    let nodes = fixture.nodes;
    let shapes = fixture
        .shapes
        .iter()
        .map(|s| port_shape(s))
        .collect::<Vec<_>>();
    let ids: Vec<_> = (1_i64..).take(nodes.len()).collect();
    let ordinary: Vec<_> = fixture
        .edges
        .iter()
        .map(|&owners| OrdinaryEdge {
            owners,
            arrowheads: [String::new(), String::new()],
            appearance: Appearance::default(),
            invisible: false,
        })
        .collect();
    let graph = linked_visibility_with_port_shapes(&nodes, &fixture.edges, 0, &shapes).unwrap();
    let weights = Weights::from_graph(&nodes, &fixture.edges).unwrap();
    let labels = vec![None; nodes.len()];
    let search =
        FlatSearch::new_with_port_shapes(&graph, &nodes, 0, &labels, weights, &shapes).unwrap();
    let mut work = 50_000_000;
    let flavor = search
        .select_flavor(&ids, &ordinary, &mut work)
        .unwrap()
        .unwrap();
    let mut paths = vec![Vec::new(); fixture.edges.len()];
    for route in search
        .materialize_selected_routes(&flavor, &ordinary, &mut work)
        .unwrap()
    {
        paths[route.edge] = route.points;
    }
    let fixtures: ExpectedRoutes =
        serde_json::from_str(include_str!("shaped_routes.json")).unwrap();
    let mut snapshots = Fixtures::new();
    snapshots.compare("edge-routing", &paths, &fixtures.raw);
    let authored = Graph {
        direction: None,
        nodes: nodes
            .iter()
            .zip(&fixture.shapes)
            .map(|(n, shape)| Node {
                id: n.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: shape.clone(),
                width: n.width,
                height: n.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: fixture
            .edges
            .iter()
            .enumerate()
            .map(|(idx, &[a, b])| Edge {
                id: idx.to_string(),
                source: nodes[a].id.clone(),
                target: nodes[b].id.clone(),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let into_layout = |paths: Vec<Vec<Point>>| Layout {
        nodes: nodes.clone(),
        edges: paths
            .into_iter()
            .enumerate()
            .map(|(idx, points)| EdgeGeometry {
                id: idx.to_string(),
                points,
                label: None,
            })
            .collect(),
    };
    let from_layout = |layout: Layout| {
        layout
            .edges
            .into_iter()
            .map(|e| e.points)
            .collect::<Vec<_>>()
    };
    let mut layout = into_layout(paths);
    crate::simplify::simplify_routes(&authored, &mut layout).unwrap();
    let mut paths = from_layout(layout);
    snapshots.compare("simplify", &paths, &fixtures.raw);
    swap_ports(
        &nodes,
        &vec![None; nodes.len()],
        &ordinary,
        &mut paths,
        &mut work,
    )
    .unwrap();
    snapshots.compare("swap", &paths, &fixtures.raw);
    search
        .straight_edges_fallback(&ordinary, &mut paths, &mut work)
        .unwrap();
    snapshots.compare("straight", &paths, &fixtures.raw);
    let mut layout = into_layout(paths);
    balance_positioned_routes(
        &nodes,
        &mut layout.edges,
        &shapes
            .iter()
            .map(|shape| PositionedBalanceNode {
                parent: None,
                container: false,
                rectangular: *shape == PortShape::Square,
                visible: true,
            })
            .collect::<Vec<_>>(),
        &fixture
            .edges
            .iter()
            .map(|&owners| PositionedBalanceEdge {
                owners,
                tree: false,
                fixed_port: owners.iter().any(|&i| shapes[i] == PortShape::Diamond),
                curve: false,
                visible: true,
            })
            .collect::<Vec<_>>(),
        &mut work,
        |_, _| Ok(0),
    )
    .unwrap();
    let mut paths = from_layout(layout);
    snapshots.compare("balance", &paths, &fixtures.balanced);
    snapshots.compare("branching", &paths, &fixtures.balanced);
    let outlines = nodes
        .iter()
        .zip(&shapes)
        .map(|(body, &shape)| PositionedOutline {
            area: Rectangle::from(body),
            shape: match shape {
                PortShape::Square | PortShape::Table(_) => ShapeOutline::Rectangle,
                PortShape::Diamond => ShapeOutline::Diamond,
                PortShape::Circle => ShapeOutline::Circle,
                PortShape::Oval => ShapeOutline::Oval,
                PortShape::Cylinder => ShapeOutline::Cylinder,
                PortShape::Hexagon => ShapeOutline::Hexagon,
                PortShape::Step => ShapeOutline::Step,
            },
        })
        .collect::<Vec<_>>();
    trace_shape_borders(&outlines, &fixture.edges, &mut paths, &mut work).unwrap();
    snapshots.compare("trace", &paths, &fixtures.traced);
    reorder_duplicate_routes(
        &ordinary,
        &mut paths,
        &vec![false; fixture.edges.len()],
        &mut work,
    )
    .unwrap();
    snapshots.compare("reorder", &paths, &fixtures.traced);
    if let Some(captures) = snapshots.live {
        assert_eq!(captures.count(), 0);
    }
}
