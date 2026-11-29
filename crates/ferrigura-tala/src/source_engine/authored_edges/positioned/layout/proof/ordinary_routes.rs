// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{ordinary_detours,ordinary_label_clearance}_test.go.

use serde::Deserialize;

use super::{AuthoredLayoutObservation, tree_captions::LayoutReceipt};
use crate::{
    Point,
    geometry::Box,
    layout_graph::geometry::{boxes_overlap, source_segment_intersection},
    limits::Cancellation,
};

#[derive(Deserialize)]
struct RouteCase {
    #[serde(flatten)]
    layout: LayoutReceipt,
    metric: Metric,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Metric {
    Wall {
        edge: usize,
        container: String,
        crossings: usize,
    },
    Mesh {
        edge: usize,
        length: f64,
        points: usize,
        crossings: usize,
    },
    OutsideCaption {
        edge: usize,
        node: usize,
        tip: f64,
        label: [f64; 4],
    },
    Incident {
        edges: [usize; 2],
        targets: [bool; 2],
        labels: [[f64; 4]; 2],
    },
}

fn cases(name: &str) -> Vec<RouteCase> {
    let all: Vec<RouteCase> =
        serde_json::from_str(include_str!("../ordinary-routes.json")).unwrap();
    all.into_iter()
        .filter(|case| case.layout.name.split('/').next() == Some(name))
        .collect()
}

fn route(result: &AuthoredLayoutObservation, edge: usize) -> Vec<Point> {
    result.edges[edge]
        .points
        .iter()
        .map(|point| point.unwrap())
        .collect()
}

fn rendered_box(result: &AuthoredLayoutObservation, object: usize) -> Box {
    let item = &result.objects[object];
    let [x, y] = item.top_left.unwrap().map(f64::trunc);
    let [width, height] = item.size.unwrap().map(f64::trunc);
    Box {
        x,
        y,
        width,
        height,
    }
}

fn coordinates(b: Box) -> [f64; 4] {
    [b.x, b.y, b.width, b.height]
}

fn segments(points: &[Point]) -> impl Iterator<Item = (Point, Point)> {
    points.windows(2).map(|pair| (pair[0], pair[1]))
}

fn box_crossings(points: &[Point], body: Box) -> usize {
    let [left, right] = [body.x, body.x + body.width];
    let [top, bottom] = [body.y, body.y + body.height];
    let corners = [
        Point { x: left, y: top },
        Point { x: right, y: top },
        Point {
            x: right,
            y: bottom,
        },
        Point { x: left, y: bottom },
        Point { x: left, y: top },
    ];
    segments(points)
        .map(|(a, b)| {
            segments(&corners)
                .filter(|&(c, d)| source_segment_intersection(a, b, c, d).is_some())
                .count()
        })
        .sum()
}

fn proper_crossings(paths: &[Vec<Point>]) -> usize {
    let mut crossings = 0;
    for (slot, first) in paths.iter().enumerate() {
        for second in &paths[..slot] {
            for (a, b) in segments(first) {
                for (c, d) in segments(second) {
                    if source_segment_intersection(a, b, c, d)
                        .is_some_and(|point| ![a, b, c, d].contains(&point))
                    {
                        crossings += 1;
                    }
                }
            }
        }
    }
    crossings
}

#[test]
fn ordinary_routes_cross_container_walls_only_where_needed() {
    let cases = cases("TestOrdinaryRoutesAvoidUnnecessaryContainerWallCrossings");
    assert_eq!(cases.len(), 2);
    for case in cases {
        let Metric::Wall {
            edge,
            container,
            crossings,
        } = case.metric
        else {
            unreachable!()
        };
        let node = case
            .layout
            .scenario
            .input
            .graph
            .nodes
            .iter()
            .position(|node| node.id == container)
            .unwrap();
        let result = case.layout.into_matching_layout();
        assert_eq!(
            box_crossings(&route(&result, edge), rendered_box(&result, node)),
            crossings
        );
    }
}

#[test]
fn ordinary_mesh_detour_keeps_one_proper_crossing_and_bounded_length() {
    let mut cases = cases("TestOrdinaryMeshDetourRemovesTwoCrossings");
    assert_eq!(cases.len(), 1);
    let case = cases.pop().unwrap();
    let Metric::Mesh {
        edge,
        length,
        points,
        crossings,
    } = case.metric
    else {
        unreachable!()
    };
    let result = case.layout.into_matching_layout();
    let paths: Vec<_> = (0..result.edges.len())
        .map(|slot| route(&result, slot))
        .collect();
    assert_eq!(proper_crossings(&paths), crossings);
    let path = &paths[edge];
    let distance = segments(path)
        .map(|(a, b)| (b.x - a.x).abs() + (b.y - a.y).abs())
        .sum::<f64>();
    assert_eq!(path.len(), points);
    assert_eq!(distance, length);
    assert!(crossings <= 1 && points <= 4 && distance <= 353.0);
}

#[test]
fn ordinary_terminal_shaft_and_arrow_clear_an_outside_node_caption() {
    let mut cases = cases("TestOrdinaryTerminalClearsOutsideLabel");
    assert_eq!(cases.len(), 1);
    let case = cases.pop().unwrap();
    let Metric::OutsideCaption {
        edge,
        node,
        tip,
        label,
    } = case.metric
    else {
        unreachable!()
    };
    let (mut arena, _) = case
        .layout
        .scenario
        .input
        .bind_layout(Cancellation::None)
        .unwrap();
    let result = case.layout.into_matching_layout();
    let slot = arena
        .ordered_graph
        .nodes
        .iter()
        .position(|state| state.input_index == node)
        .unwrap();
    let body = rendered_box(&result, node);
    arena.node_state[slot].top_left = Some(Point {
        x: body.x,
        y: body.y,
    });
    arena.ordered_graph.nodes[slot].width = body.width;
    arena.ordered_graph.nodes[slot].height = body.height;
    let object = &result.objects[node];
    let native = arena.source_label_host(slot).unwrap().caption_box(
        object.label_position.unwrap(),
        object.label_size.map(|side| side as f64),
    );
    assert_eq!(coordinates(native), label);
    let points = route(&result, edge);
    let [a, b] = points.as_slice() else {
        panic!("expected straight arrival")
    };
    assert_eq!(a.x, b.x);
    assert_eq!(b.x, tip);
    assert!(tip + 8.0 <= native.x || tip - 8.0 >= native.x + native.width);
}

#[test]
fn ordinary_incident_wires_and_terminal_captions_remain_separate() {
    let cases = cases("TestOrdinaryIncidentLabelClearance");
    assert_eq!(cases.len(), 2);
    for case in cases {
        let Metric::Incident {
            edges,
            targets,
            labels,
        } = case.metric
        else {
            unreachable!()
        };
        let (arena, _) = case
            .layout
            .scenario
            .input
            .bind_layout(Cancellation::None)
            .unwrap();
        let result = case.layout.into_matching_layout();
        let areas = std::array::from_fn::<_, 2, _>(|side| {
            let slot = arena.view(arena.root()).edges[edges[side]];
            let mut route = route(&result, edges[side]);
            let mut end = usize::from(targets[side]);
            if arena.ordered_graph.edges[slot].reversed_for_layout {
                route.reverse();
                end = 1 - end;
            }
            arena
                .source_position_route_caption(slot, end, &route)
                .unwrap()
                .unwrap()
                .area
        });
        assert_eq!(areas.map(coordinates), labels);
        assert!(!boxes_overlap(areas[0], areas[1], 0.0));
        assert_eq!(box_crossings(&route(&result, edges[0]), areas[1]), 0);
    }
}
