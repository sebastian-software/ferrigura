// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde_json::json;

use super::*;
use crate::{layout_graph::source_trees::source_fixture, limits::CancelReason};

fn channel(kind: D2ShapeKind, target_x: f64, turn_x: f64) -> GraphArena {
    let nodes = [0.0, target_x]
        .into_iter()
        .enumerate()
        .map(|(slot, x)| {
            json!({
                "id": slot + 1, "topLeft": {"x": x, "y": slot as f64 * 200.0},
                "width": 100, "height": 100, "fixed": false, "table": kind == D2ShapeKind::Table,
                "isContainer": false, "forceHierarchy": false, "active": true, "ownsGraph": true,
                "nears": []
            })
        })
        .collect::<Vec<_>>();
    let route = [
        Point { x: 100.0, y: 50.0 },
        Point { x: turn_x, y: 50.0 },
        Point {
            x: turn_x,
            y: 250.0,
        },
        Point {
            x: target_x.max(100.0),
            y: 250.0,
        },
    ];
    let input = serde_json::from_value(json!({
        "nodes": nodes,
        "edges": [{"id": 10, "from": 1, "to": 2, "route": route, "arrows": ["", ""]}],
        "containers": [[null, [1, 2]]], "sequences": [], "rootHierarchy": false,
        "extractOnly": false
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    for node in &mut arena.node_state {
        node.source_shape = Some(kind);
        if kind == D2ShapeKind::Table {
            node.table_columns = 1;
        }
    }
    if kind == D2ShapeKind::Table {
        arena.edge_columns.insert(0, [Some(0), Some(0)]);
    }
    arena
}

fn route(arena: &GraphArena) -> &crate::layout_graph::source_views::edge_routes::EdgeRoute {
    &arena.edge_routes[&0]
}

struct RouteState {
    points: Vec<Point>,
    backing: *const Point,
    capacity: usize,
}

impl RouteState {
    fn capture(arena: &GraphArena) -> Self {
        let points = route(arena);
        Self {
            points: points.to_vec(),
            backing: points.as_ptr(),
            capacity: points.capacity(),
        }
    }

    fn assert_restored(&self, arena: &GraphArena) {
        let points = route(arena);
        assert_eq!(*points, self.points);
        assert_eq!(points.as_ptr(), self.backing);
        assert_eq!(points.capacity(), self.capacity);
    }
}

#[test]
fn source_nudge_centers_square_diamond_and_table_corridors_preserving_ports() {
    for kind in [
        D2ShapeKind::Square,
        D2ShapeKind::Diamond,
        D2ShapeKind::Table,
    ] {
        let mut arena = channel(kind, 300.0, 120.0);
        let view = arena.root();
        let before = route(&arena).clone();
        let nodes = [0, 1].map(|slot| arena.node_state[slot].top_left);
        arena
            .source_nudge_edge_channels(view, Cancellation::None)
            .unwrap();
        let after = route(&arena);
        assert_eq!([after[0], after[3]], [before[0], before[3]]);
        assert_eq!([0, 1].map(|slot| arena.node_state[slot].top_left), nodes);
        assert!((after[1].x - 200.0).abs() <= EPSILON);
        assert!((after[2].x - 200.0).abs() <= EPSILON);
        assert_eq!([after[1].y, after[2].y], [before[0].y, before[3].y]);
        let settled = RouteState::capture(&arena);
        arena
            .source_nudge_edge_channels(view, Cancellation::None)
            .unwrap();
        settled.assert_restored(&arena);
    }
}

#[test]
fn source_nudge_keeps_unbounded_corridors_on_original_backing() {
    let mut arena = channel(D2ShapeKind::Square, 0.0, 160.0);
    let view = arena.root();
    let before = RouteState::capture(&arena);
    arena
        .source_nudge_edge_channels(view, Cancellation::None)
        .unwrap();
    before.assert_restored(&arena);
}

#[test]
fn source_nudge_restores_live_mutation_and_preserves_work_limit() {
    let mut arena = channel(D2ShapeKind::Square, 300.0, 120.0);
    let view = arena.root();
    let before = RouteState::capture(&arena);
    let moved = Cell::new(false);
    let cancel_when_moved = || moved.get().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Poll(&cancel_when_moved);
    let result = arena.run_source_route_stage(view, &[], STAGE, cancellation, |arena, guard| {
        arena.nudge_live_channels(view, guard, &|current| {
            if route(current) != &before.points {
                moved.set(true);
            }
            current.source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})
        })
    });
    assert!(moved.get());
    assert_eq!(result, Err(Error::Cancelled));
    before.assert_restored(&arena);

    assert_eq!(
        arena.source_nudge_channels_observed(view, Cancellation::None, 1, false, |_| {}),
        Err(Error::WorkLimit)
    );
    before.assert_restored(&arena);
}

#[test]
fn source_nudge_skips_oversized_slices_before_allocating_snapshots() {
    for inventory in 0..3 {
        let mut arena = channel(D2ShapeKind::Square, 300.0, 120.0);
        let view = arena.root();
        match inventory {
            0 => arena
                .view_mut(view)
                .nodes
                .resize(MAX_CHANNEL_SEGMENTS + 1, 0),
            1 => arena
                .view_mut(view)
                .edges
                .resize(MAX_CHANNEL_SEGMENTS + 1, 0),
            _ => arena
                .edge_routes
                .get_mut(&0)
                .unwrap()
                .resize(MAX_CHANNEL_SEGMENTS + 1, Point { x: 300.0, y: 250.0 }),
        }
        let before = RouteState::capture(&arena);
        arena
            .source_nudge_channels_observed(view, Cancellation::None, 1, false, |_| {})
            .unwrap();
        let allocations = allocation_counter::measure(|| {
            for _ in 0..100 {
                arena
                    .source_nudge_edge_channels(view, Cancellation::None)
                    .unwrap();
            }
        });
        assert_eq!(allocations.count_total, 0);
        before.assert_restored(&arena);
    }
}
