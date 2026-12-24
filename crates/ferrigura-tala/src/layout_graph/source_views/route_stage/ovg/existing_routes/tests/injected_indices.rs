// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/standalone_router_test.go.

use super::*;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::source_views::{route_stage::MAX_ROUTE_STAGE_WORK, tests::arena};
use crate::node_shape::D2ShapeKind;

const SELECTED: usize = 2;
const PACKAGE: usize = 3;

fn positioned_graph() -> GraphArena {
    let mut arena = arena(5, &[[4, 2], [3, 0], [2, 4]]);
    for (slot, (shape, [x, y, width, height])) in [
        (D2ShapeKind::RealSquare, [782.0, 21.0, 62.0, 61.0]),
        (D2ShapeKind::Package, [0.0, 287.0, 96.0, 110.0]),
        (D2ShapeKind::Cylinder, [265.0, 261.0, 88.0, 87.0]),
        (D2ShapeKind::Package, [550.0, 269.0, 96.0, 82.0]),
        (D2ShapeKind::Person, [808.0, 264.0, 60.0, 64.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let body = &mut arena.ordered_graph.nodes[slot];
        body.id = i64::try_from(slot + 4).unwrap();
        (body.width, body.height) = (width, height);
        arena.node_state[slot].source_shape = Some(shape);
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    for (slot, coordinates) in [
        [
            [838.0, 328.0],
            [838.0, 414.0],
            [309.0, 414.0],
            [309.0, 348.0],
        ],
        [
            [598.0, 269.0],
            [598.0, 116.0],
            [813.0, 116.0],
            [813.0, 82.0],
        ],
    ]
    .into_iter()
    .enumerate()
    {
        arena
            .edge_routes
            .insert(slot, Vec::from(coordinates.map(|[x, y]| Point { x, y })));
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.target_arrow = false;
    }
    arena
}

fn assert_standalone_keeps_routes_away_from_the_package(arena: &GraphArena) {
    let points = arena.port_path(SELECTED);
    assert!(points.len() >= 2);
    for pair in points.windows(2) {
        assert!(
            !arena
                .source_node_passes_through(PACKAGE, pair[0], pair[1])
                .unwrap()
        );
    }
}

fn observe(name: &str, arena: &GraphArena, ovg: Option<&SourceOvg>) {
    if std::env::var_os("TALA_SOURCE_INJECTED_ROUTES").is_none() {
        return;
    }
    let point_bits =
        |point: Point| [point.x, point.y].map(|coord| format!("{:016x}", coord.to_bits()));
    let route_bits: Vec<_> = (0..3)
        .map(|edge| {
            arena
                .port_path(edge)
                .iter()
                .copied()
                .map(point_bits)
                .collect::<Vec<_>>()
        })
        .collect();
    let vertices = ovg.map(|ovg| {
        ovg.active.iter().map(|&node| {
        json!({"index": ovg.states[node].index, "point": point_bits(ovg.vertices[node].point)})
    }).collect::<Vec<_>>()
    });
    println!(
        "TALA_SOURCE_INJECTED_ROUTES {}",
        json!({"name": name, "routes": route_bits, "vertices": vertices})
    );
}

#[test]
fn source_additional_routing_indexes_each_injected_visibility_vertex() {
    let mut arena = positioned_graph();
    let view = arena.root();
    arena.compute_cell_size(view);
    let routed = arena
        .route_source_additional_edges(
            view,
            &[SELECTED],
            &FastHashSet::from_iter([SELECTED]),
            OvgBuildLimits::default(),
            Cancellation::None,
        )
        .unwrap();
    for (index, &node) in routed.visibility.active.iter().enumerate() {
        assert_eq!(routed.visibility.states[node].index, index);
    }
    assert_standalone_keeps_routes_away_from_the_package(&arena);
    observe("additional", &arena, Some(&routed.visibility));
}

#[test]
fn source_positioned_routing_avoids_the_package_with_injected_vertices() {
    let mut arena = positioned_graph();
    let originals: [_; 2] = [0, 1].map(|edge| {
        let points = &arena.edge_routes[&edge];
        (points.as_ptr(), points.clone())
    });
    arena
        .route_source_positioned_edges_with_limits(
            arena.root(),
            &[SELECTED],
            OvgBuildLimits::default(),
            MAX_ROUTE_STAGE_WORK,
            Cancellation::None,
        )
        .unwrap();
    for (edge, (address, points)) in originals.into_iter().enumerate() {
        assert_eq!(arena.edge_routes[&edge].as_ptr(), address);
        assert_eq!(arena.edge_routes[&edge], points);
    }
    assert_standalone_keeps_routes_away_from_the_package(&arena);
    observe("standalone", &arena, None);
}
