// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;
use crate::layout_graph::Label;
use crate::layout_graph::source_trees::source_fixture;
use crate::layout_graph::source_views::EdgeLabelState;
use crate::layout_graph::source_views::route_stage::{
    SourceRouteGuard,
    ovg::{OvgBuildLimits, SourceOvgBuild, post_sweep::PostSweepVisibility},
};
use crate::limits::Cancellation;

#[derive(Deserialize)]
struct Fixture {
    shape: String,
    origin: Point,
    size: [f64; 2],
    columns: usize,
    split: bool,
    center: Option<Point>,
    edges: Vec<FixtureEdge>,
}

#[derive(Deserialize)]
struct FixtureEdge {
    #[serde(default)]
    neighbor: bool,
    arrows: [String; 2],
    #[serde(default)]
    label: Option<[f64; 2]>,
    #[serde(default)]
    columns: [Option<usize>; 2],
}

impl Fixture {
    fn arena(&self) -> GraphArena {
        let [width, height] = self.size;
        let nodes = [
            self.origin,
            Point {
                x: 1050.0,
                y: 500.0,
            },
        ]
        .map(|point| {
            json!({
                "topLeft": point, "width": width, "height": height, "fixed": false,
                "isContainer": false, "table": false, "forceHierarchy": false, "active": true,
                "ownsGraph": true, "nears": []
            })
        });
        let mut nodes = nodes;
        for (slot, node) in nodes.iter_mut().enumerate() {
            node["id"] = json!(slot + 1);
        }
        let edges: Vec<_> = self.edges.iter().enumerate().map(|(slot, edge)| json!({
            "id": slot + 1, "from": 1, "to": if edge.neighbor { 2 } else { 1 }, "arrows": edge.arrows,
        })).collect();
        let input = serde_json::from_value(json!({
            "nodes": nodes, "edges": edges, "containers": [], "sequences": [],
            "rootHierarchy": false, "extractOnly": false
        }))
        .unwrap();
        let mut arena = source_fixture(&input).unwrap();
        arena.node_state[0].source_shape = D2ShapeKind::from_type_name(&self.shape);
        arena.node_state[0].table_columns = self.columns;
        arena.node_state[0].separate_loop_corners = self.split;
        for (edge, facts) in self.edges.iter().enumerate() {
            arena.edge_arrowheads.insert(edge, facts.arrows.clone());
            arena.edge_columns.insert(edge, facts.columns);
            arena.edge_routes.insert(
                edge,
                vec![Point {
                    x: edge as f64,
                    y: -7.0,
                }],
            );
            if let Some([width, height]) = facts.label {
                arena.ordered_graph.edges[edge].label = Some(Label {
                    text: "loop".to_owned(),
                    width,
                    height,
                });
                arena.edge_labels.insert(
                    edge,
                    EdgeLabelState {
                        anchor: Some(Anchor::OutsideBottomRight),
                        fixed: edge.is_multiple_of(2),
                        percentage: 0.1875,
                    },
                );
            }
        }
        arena
    }

    fn run(&self) -> (GraphArena, SourceOvg, Vec<NativeLoopRoute>) {
        let mut arena = self.arena();
        let root = arena.root();
        let mut ovg = SourceOvg::new(vec![0]);
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
        ovg.add_ports(&arena, root, &mut work, &mut stage).unwrap();
        if let Some(point) = self.center {
            let center = ovg.register_center(0, point, true);
            ovg.activate_center(center);
        } else {
            arena
                .finalize_source_ovg(root, &mut ovg, &mut work, &mut stage)
                .unwrap();
        }
        let slots = (ovg.vertices.len(), ovg.active.len(), ovg.edges.len());
        let routes = arena.route_source_loops(0, &ovg).unwrap();
        assert_eq!(
            slots,
            (ovg.vertices.len(), ovg.active.len(), ovg.edges.len())
        );
        (arena, ovg, routes)
    }
}

#[derive(Serialize)]
struct Trace {
    edge: usize,
    points: Vec<[String; 2]>,
    vertices: Vec<Option<usize>>,
    ports: [[String; 2]; 2],
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_LOOP_ROUTING_INPUT from the pinned Go oracle"]
fn source_loop_routes_match_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_LOOP_ROUTING_INPUT")
        .expect("set TALA_SOURCE_LOOP_ROUTING_INPUT");
    let fixtures: Vec<Fixture> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for fixture in fixtures {
        let (arena, ovg, routes) = fixture.run();
        let routes: Vec<_> = routes
            .into_iter()
            .map(|route| Trace {
                edge: route.edge,
                points: route.points.into_iter().map(bits).collect(),
                vertices: route.vertices,
                ports: route.ports.map(bits),
            })
            .collect();
        let installed: Vec<_> = (0..fixture.edges.len())
            .map(|edge| {
                let route = &arena.edge_routes[&edge];
                let points: Vec<_> = route.iter().copied().map(bits).collect();
                (
                    points,
                    route.capacity(),
                    arena.edge_labels.get(&edge).map(|state| {
                        (
                            state.anchor,
                            state.fixed,
                            bits(Point {
                                x: state.percentage,
                                y: 0.0,
                            })[0]
                                .clone(),
                        )
                    }),
                )
            })
            .collect();
        let center = ovg.center(0).unwrap();
        println!(
            "TALA_SOURCE_LOOP_ROUTING {}",
            json!({
                "routes": routes, "installed": installed, "center": [json!(center), json!(bits(ovg.point(center)))]
            })
        );
    }
}

fn bits(Point { x, y }: Point) -> [String; 2] {
    [x, y].map(|value| format!("{:016x}", value.to_bits()))
}

fn square(edges: &[([&str; 2], Option<[f64; 2]>)]) -> Fixture {
    Fixture {
        shape: "Square".to_owned(),
        origin: Point { x: 0.0, y: 0.0 },
        size: [100.0, 100.0],
        columns: 0,
        split: false,
        center: None,
        edges: edges
            .iter()
            .map(|&(arrows, label)| FixtureEdge {
                neighbor: false,
                arrows: arrows.map(str::to_owned),
                label,
                columns: [None; 2],
            })
            .collect(),
    }
}

#[test]
fn source_loop_ignores_an_ordinary_incident_edge() {
    let mut fixture = square(&[(["", ""], None)]);
    fixture.edges[0].neighbor = true;
    let (arena, _, routes) = fixture.run();
    assert!(routes.is_empty());
    assert_eq!(arena.edge_routes[&0], [Point { x: 0.0, y: -7.0 }]);
}

#[test]
fn source_loop_uses_detached_ports_between_two_identical_center_slots() {
    let (_, ovg, routes) = square(&[(["", ""], None)]).run();
    let [route] = routes.as_slice() else {
        panic!("one self-loop required");
    };
    assert_eq!(route.edge, 0);
    let center = ovg.center(0).unwrap();
    let snap_ports = ovg.ports(0);
    assert_eq!(
        route.ports,
        [ovg.point(snap_ports[3]), ovg.point(snap_ports[0])]
    );
    assert_eq!(
        route.vertices,
        [Some(center), None, None, None, None, None, Some(center)]
    );
    assert_eq!(route.points.len(), 7);
    assert_eq!(ovg.vertex_at(route.ports[0]), Some(snap_ports[3]));
    assert_eq!(route.points[1], route.ports[0]);
    assert_eq!(route.points[5], route.ports[1]);
}

#[test]
fn source_loop_pairs_follow_arrow_categories() {
    let fixture = square(&[
        (["none", "none"], None),
        (["triangle", "triangle"], None),
        (["triangle", "none"], None),
    ]);
    let (_, ovg, routes) = fixture.run();
    assert_eq!(
        routes.iter().map(|route| route.edge).collect::<Vec<_>>(),
        [2, 1, 0]
    );
    let indices = [[3, 0], [2, 9], [6, 5]];
    for (route, [from, to]) in routes.iter().zip(indices) {
        assert_eq!(
            route.ports,
            [ovg.point(ovg.ports(0)[from]), ovg.point(ovg.ports(0)[to])]
        );
    }
}

#[test]
fn source_loop_supports_four_one_sided_and_symmetric_arrow_categories() {
    let (arena, _, routes) = square(&[
        (["triangle", "none"], None),
        (["none", "triangle"], None),
        (["triangle", "triangle"], None),
        (["none", "none"], None),
    ])
    .run();
    assert_eq!(routes.len(), 4);
    let mut ports: Vec<_> = routes.iter().map(|route| route.ports.map(bits)).collect();
    ports.sort_unstable();
    ports.dedup();
    assert_eq!(ports.len(), 4);
    assert!(arena.edge_routes.values().all(|route| route.len() == 5));
}

#[test]
fn source_loop_nests_larger_labels_after_smaller_routes() {
    let (arena, _, _) = square(&[
        (["none", "none"], None),
        (["triangle", "triangle"], None),
        (["triangle", "none"], None),
        (["triangle", "none"], None),
        (["triangle", "triangle"], Some([100.0, 100.0])),
    ])
    .run();
    let area = |edge| {
        let [mut left, mut top, mut right, mut bottom] = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for point in &arena.edge_routes[&edge] {
            left = left.min(point.x);
            top = top.min(point.y);
            right = right.max(point.x);
            bottom = bottom.max(point.y);
        }
        (right - left) * (bottom - top)
    };
    assert!(area(3) > area(1));
}

fn ordered(arena: &GraphArena) -> Vec<usize> {
    edges_in_order(
        &arena.ordered_graph.nodes[0].incident_edges,
        &arena.ordered_graph.edges,
        &arena.edge_arrowheads,
    )
}

#[test]
fn source_loop_order_preserves_equal_label_order() {
    let arena = square(&[
        (["", ""], Some([10.0, 10.0])),
        (["", ""], Some([20.0, 10.0])),
        (["", ""], Some([20.0, 5.0])),
        (["", ""], Some([5.0, 10.0])),
    ])
    .arena();
    assert_eq!(ordered(&arena), [3, 0, 2, 1]);
    assert_eq!(arena.ordered_graph.nodes[0].incident_edges, [0, 1, 2, 3]);
}

#[test]
fn source_loop_order_preserves_one_sided_arrow_order() {
    let arena = square(&[
        (["", "triangle"], None),
        (["", ""], None),
        (["triangle", ""], None),
    ])
    .arena();
    assert_eq!(ordered(&arena), [0, 2, 1]);
}

#[test]
fn source_loop_order_preserves_nan_label_tie() {
    let arena = square(&[
        (["", ""], Some([f64::NAN, 10.0])),
        (["", ""], Some([10.0, 10.0])),
    ])
    .arena();
    assert_eq!(ordered(&arena), [0, 1]);
}
