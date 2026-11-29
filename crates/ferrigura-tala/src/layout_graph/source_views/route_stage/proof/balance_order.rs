// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/balance_order_test.go.

use super::*;
use crate::geometry::Box;

#[derive(Deserialize)]
struct Witness {
    name: String,
    input: SourceRouteStageScenario,
    expected: Expected,
}

#[derive(Deserialize)]
struct Expected {
    routes: Vec<Vec<[String; 2]>>,
}

fn strict_crossings(edges: &[&[Point]]) -> usize {
    let mut count = 0;
    for (index, route) in edges.iter().enumerate() {
        for other in &edges[index + 1..] {
            for pair in route.windows(2) {
                for next in other.windows(2) {
                    let (mut p, mut q, mut r, mut s) = (pair[0], pair[1], next[0], next[1]);
                    if p.y == q.y && r.x == s.x {
                        (p, q, r, s) = (r, s, p, q);
                    }
                    count += usize::from(
                        p.x == q.x
                            && r.y == s.y
                            && p.x > r.x.min(s.x)
                            && p.x < r.x.max(s.x)
                            && r.y > p.y.min(q.y)
                            && r.y < p.y.max(q.y),
                    );
                }
            }
        }
    }
    count
}

fn contains_on_body(node: Box, point: Point) -> bool {
    let right = node.x + node.width;
    let bottom = node.y + node.height;
    (node.x..=right).contains(&point.x) && (node.y..=bottom).contains(&point.y)
}

#[test]
fn source_balance_preserves_container_route_order_and_improves_lane() {
    let cases: Vec<Witness> = serde_json::from_str(include_str!("balance-order.json")).unwrap();
    assert_eq!(cases.len(), 8);
    for Witness {
        name,
        input,
        expected,
    } in cases
    {
        let (mut arena, view) = input.arena().unwrap();
        let nodes = arena.view(view).nodes.clone();
        let edges = arena.view(view).edges.clone();
        let boxes: Vec<_> = nodes
            .iter()
            .map(|&node| arena.node_box(node).unwrap())
            .collect();
        let routes: Vec<_> = edges
            .iter()
            .map(|edge| arena.edge_routes[edge].as_slice())
            .collect();
        assert_eq!(strict_crossings(&routes), 0, "{name}");
        let length = |points: &[Point]| {
            points
                .windows(2)
                .map(|pair| (pair[0].x - pair[1].x).abs() + (pair[0].y - pair[1].y).abs())
                .sum::<f64>()
        };
        assert_eq!(length(routes[4]), 215.0, "{name}");
        arena
            .balance_source_edge_segments(view, Cancellation::None)
            .unwrap();

        let routes: Vec<_> = edges
            .iter()
            .map(|edge| arena.edge_routes[edge].as_slice())
            .collect();
        assert_eq!(strict_crossings(&routes), 0, "{name}");
        assert!(length(routes[4]) < 215.0, "{name}");
        assert_eq!(routes.len(), expected.routes.len());
        for ((&edge, &points), go) in edges.iter().zip(&routes).zip(expected.routes) {
            let endpoints = &arena.ordered_graph.edges[edge];
            assert!(
                contains_on_body(arena.node_box(endpoints.from).unwrap().unwrap(), points[0]),
                "{name}"
            );
            assert!(
                contains_on_body(
                    arena.node_box(endpoints.to).unwrap().unwrap(),
                    *points.last().unwrap()
                ),
                "{name}"
            );
            let bits: Vec<_> = points
                .iter()
                .map(|point| [point.x, point.y].map(|value| format!("{:016x}", value.to_bits())))
                .collect();
            assert_eq!(bits, go, "{name}");
        }
        let balanced_boxes: Vec<_> = nodes
            .iter()
            .map(|&node| arena.node_box(node).unwrap())
            .collect();
        assert_eq!(boxes, balanced_boxes, "{name}");
    }
}
