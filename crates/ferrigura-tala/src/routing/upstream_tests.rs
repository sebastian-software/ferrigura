// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, internal/routing/loop_router{,_correctness}_test.go.

use super::*;
use crate::layout_graph::Appearance;
use crate::ovg_seed::flat_search::{
    FixedLoop, FlatSearch, Flavor, OrdinaryEdge, RouteStrategy, Weights,
};
use crate::ovg_seed::rectangular_linked_visibility;

fn node() -> NodeGeometry {
    NodeGeometry {
        id: "1".into(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    }
}

fn edge(id: usize, [source_arrow, target_arrow]: [bool; 2]) -> Edge {
    Edge {
        id: id.to_string(),
        source: "1".into(),
        target: "1".into(),
        source_arrow,
        target_arrow,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}

fn raw_arrowheads(edge: &Edge) -> [bool; 2] {
    [edge.source_arrow, edge.target_arrow]
}

#[test]
fn an_ordinary_connector_is_not_a_self_loop() {
    let mut ordinary = edge(1, [false, false]);
    ordinary.target = "2".into();
    assert!(rectangle_loops_in_routing_order(&node(), &[ordinary], raw_arrowheads).is_empty());
}

fn raw_loop_routes(node: &NodeGeometry, loops: &[Edge]) -> Vec<(usize, Vec<Point>)> {
    let graph = rectangular_linked_visibility(std::slice::from_ref(node), &[]).unwrap();
    let weights = Weights::from_graph(std::slice::from_ref(node), &[]).unwrap();
    let search = FlatSearch::new(&graph, std::slice::from_ref(node), &[None], weights).unwrap();
    let edges: Vec<_> = loops
        .iter()
        .map(|edge| OrdinaryEdge {
            owners: [0, 0],
            arrowheads: raw_arrowheads(edge)
                .map(|present| if present { "triangle" } else { "" }.into()),
            appearance: Appearance::default(),
            invisible: false,
        })
        .collect();
    let shapes = rectangle_loops_in_routing_order(node, loops, raw_arrowheads);
    let fixed: Vec<_> = shapes
        .iter()
        .map(|(edge, points)| FixedLoop {
            edge: *edge,
            points,
        })
        .collect();
    let mut work = usize::MAX;
    let routes = search
        .route_flavor_with_fixed_loops(Flavor::Default, &[1], &edges, &fixed, &mut work)
        .unwrap()
        .unwrap();
    routes
        .routes
        .iter()
        .map(|choice| {
            assert_eq!(choice.strategy, RouteStrategy::Loop);
            assert_eq!(choice.route.vertices.first(), graph.centers_by_node.first());
            assert_eq!(choice.route.vertices.last(), graph.centers_by_node.first());
            (
                choice.edge,
                search.raw_route_points(&routes, &choice.route).unwrap(),
            )
        })
        .collect()
}

#[test]
fn rectangular_loop_has_seven_visibility_vertices_and_quarter_ports() {
    let host = node();
    let graph = rectangular_linked_visibility(std::slice::from_ref(&host), &[]).unwrap();
    let routes = raw_loop_routes(&host, &[edge(0, [false, false])]);
    assert_eq!(routes.len(), 1);
    let (index, points) = &routes[0];
    assert_eq!(*index, 0);
    assert_eq!(points.len(), 7);
    assert_eq!(points[1], graph.vertices[graph.ports_by_node[0][3]].point);
    assert_eq!(points[5], graph.vertices[graph.ports_by_node[0][0]].point);
}

#[test]
fn rectangle_loop_arrowhead_categories_get_the_reference_port_pairs() {
    let host = node();
    let graph = rectangular_linked_visibility(std::slice::from_ref(&host), &[]).unwrap();
    let edges = [
        edge(0, [false, false]),
        edge(1, [true, true]),
        edge(2, [true, false]),
    ];
    let routes = raw_loop_routes(&host, &edges);
    let order: Vec<_> = routes.iter().map(|(index, _)| *index).collect();
    assert_eq!(order, [2, 1, 0]);
    for ((_, route), pair) in routes.iter().zip([[3, 0], [2, 9], [6, 5]]) {
        let [first, last] = pair.map(|port| graph.vertices[graph.ports_by_node[0][port]].point);
        assert_eq!([route[1], route[5]], [first, last]);
    }
}

#[test]
fn routes_all_four_raw_arrowhead_categories_on_distinct_corners() {
    let arrows = [[true, false], [false, true], [true, true], [false, false]];
    let edges = std::array::from_fn::<_, 4, _>(|index| edge(index, arrows[index]));
    let routes = rectangle_loops_in_routing_order(&node(), &edges, raw_arrowheads);
    assert_eq!(routes.len(), 4);
    let mut ports = Vec::new();
    for (_, route) in routes {
        assert_eq!(route.len(), 5);
        let pair = [route[0], route[4]];
        assert!(!ports.contains(&pair));
        ports.push(pair);
    }
}

#[test]
fn nest_larger_labeled_loops_after_smaller_loops_in_the_same_arrowhead_class() {
    let mut edges = [
        edge(0, [false, false]),
        edge(1, [true, true]),
        edge(2, [true, true]),
        edge(3, [true, true]),
        edge(4, [true, true]),
    ];
    edges[4].label = "largest".into();
    edges[4].label_width = 100.0;
    edges[4].label_height = 100.0;
    let routes = rectangle_loops_in_routing_order(&node(), &edges, raw_arrowheads);
    let route = |edge| &routes.iter().find(|(index, _)| *index == edge).unwrap().1;
    let area = |edge| {
        let points: &[Point; 5] = route(edge);
        let [port, _, corner, _, other_port] = *points;
        (corner.x - port.x).abs() * (corner.y - other_port.y).abs()
    };
    assert!(area(3) > area(1));
    assert_eq!(
        routes.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
        [1, 2, 3, 4, 0]
    );
}

#[test]
fn matches_all_pinned_go_ordered_loop_points_for_arrowheads_and_measured_caption_offsets() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct EdgeSpec {
        source_arrow: bool,
        target_arrow: bool,
        width: f64,
        height: f64,
    }
    #[derive(serde::Deserialize)]
    struct Route {
        edge: usize,
        points: [[f64; 2]; 5],
    }
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        edges: Vec<EdgeSpec>,
        routes: Vec<Route>,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!("named-loop-routes.json")).unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        let edges: Vec<_> = case
            .edges
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let mut edge = edge(index, [row.source_arrow, row.target_arrow]);
                if row.width > 0.0 && row.height > 0.0 {
                    edge.label = "caption".into();
                    edge.label_width = row.width;
                    edge.label_height = row.height;
                }
                edge
            })
            .collect();
        let expected: Vec<_> = case
            .routes
            .into_iter()
            .map(|row| (row.edge, row.points.map(|[x, y]| Point { x, y })))
            .collect();
        assert_eq!(
            rectangle_loops_in_routing_order(&node(), &edges, raw_arrowheads),
            expected,
            "{}",
            case.name
        );
    }
}
