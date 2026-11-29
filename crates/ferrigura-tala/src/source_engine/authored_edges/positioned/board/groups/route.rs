// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_groups.go (routeBoardPlan).

use std::collections::HashMap;

use super::super::{BoardEdge, BoardRoutes, RoutePatch, board_point, leaf::port_touches};
use super::{Board, BoardPatch, Rect};
use crate::{
    Point,
    layout_graph::source_views::{
        GraphArena,
        route_stage::{MAX_ROUTE_STAGE_WORK, OvgBuildLimits},
    },
    limits::{Cancellation, WorkGuard},
    positioned_routes::source_positioned_projection,
    quality::EVALUATION_LIMIT,
};

pub(super) fn plan(
    previous: &Board<'_>,
    current: &Board<'_>,
    planned: &[[f64; 4]],
    moved: &HashMap<usize, usize>,
    cancellation: Cancellation<'_>,
) -> Option<BoardPatch> {
    let source = current.source;
    let mut arena = source.translate(cancellation).ok()?;
    arena
        .apply_source_object_constraints(&source.objects, true, cancellation)
        .ok()?;
    arena
        .bind_source_authored_node_ids(&source.objects, source.root_id.as_deref(), cancellation)
        .ok()?;
    let handles: Vec<_> = current.edges.iter().map(|edge| edge.handle).collect();
    let order: Vec<_> = handles.iter().copied().map(Some).collect();
    arena
        .bind_source_authored_edges(&source.objects, &source.edges, &order, true, cancellation)
        .ok()?;
    source
        .bind_source_paint(&mut arena, &order, cancellation)
        .ok()?;
    let view = arena.root();
    // The authored host is immutable until commit. Restore the rigid-shifted
    // candidate input before taking the baseline and evaluating alternatives.
    for (slot, node) in arena.ordered_graph.nodes.iter().enumerate() {
        let [x, y, ..] = current.nodes[node.input_index].body;
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    for (slot, edge) in current.edges.iter().enumerate() {
        bind_path(&mut arena, slot, edge.path.clone());
    }
    let baseline = arena
        .source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})
        .ok()?;

    let mut fresh = Rect::default();
    let mut trial = Rect::default();
    for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        let [x, y, width, height] = planned[node.input_index];
        arena.node_state[slot].top_left = Some(Point { x, y });
        node.width = width;
        node.height = height;
        fresh = fresh.union(Rect::outer(current.nodes[node.input_index].body));
        trial = trial.union(Rect::outer(planned[node.input_index]));
    }
    if trial.width() * trial.height() > 2 * fresh.width() * fresh.height() {
        return None;
    }

    let old_edges: HashMap<_, _> = previous
        .edges
        .iter()
        .map(|edge| (edge.identity.as_str(), edge))
        .collect();
    let mut changed = Vec::new();
    for (slot, edge) in current.edges.iter().enumerate() {
        let bodies = edge.endpoints.map(|node| planned[node]);
        let preserved = old_edges
            .get(edge.identity.as_str())
            .and_then(|edge| preserve(previous, edge, bodies))
            .or_else(|| {
                moved
                    .get(&slot)
                    .and_then(|&old| preserve(previous, &previous.edges[old], bodies))
            })
            .or_else(|| preserve(current, edge, bodies));
        if let Some(path) = preserved {
            bind_path(&mut arena, slot, path);
        } else {
            changed.push(slot);
        }
    }
    let reroute = |arena: &mut GraphArena, selected: &[usize]| {
        arena.route_source_positioned_edges_with_limits(
            view,
            selected,
            OvgBuildLimits::default(),
            MAX_ROUTE_STAGE_WORK,
            cancellation,
        )
    };
    let acceptable = |arena: &GraphArena| {
        for (slot, edge) in arena.ordered_graph.edges.iter().enumerate() {
            let [from, to] = [edge.from, edge.to]
                .map(|node| planned[arena.ordered_graph.nodes[node].input_index]);
            let Some(points) = arena.edge_routes.get(&slot) else {
                return false;
            };
            let [first, .., last] = points.as_slice() else {
                return false;
            };
            if !port_touches(from, *first) || !port_touches(to, *last) {
                return false;
            }
        }
        arena
            .source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})
            .is_ok_and(|after| {
                after.preserves(&baseline)
                    && after.route_length <= baseline.route_length * 1.6 + 1.0
            })
    };
    if !changed.is_empty() {
        reroute(&mut arena, &changed).ok()?;
    }
    let all: Vec<_> = (0..current.edges.len()).collect();
    if !acceptable(&arena)
        && (changed.len() == all.len() || reroute(&mut arena, &all).is_err() || !acceptable(&arena))
    {
        return None;
    }
    if arena
        .edge_routes
        .values()
        .flatten()
        .any(|&point| !board_point(point))
    {
        return None;
    }
    let guard = WorkGuard::new(cancellation, "board continuation", i64::MAX).ok()?;
    let routes = source_positioned_projection(&mut arena, &all, &handles, &guard).ok()?;
    let patch = RoutePatch::prepare(handles, routes, &HashMap::new(), cancellation).ok()?;
    if cancellation.reason().is_some() {
        return None;
    }
    Some(BoardPatch {
        bodies: planned.to_vec(),
        routes: BoardRoutes::Routed(patch),
    })
}

fn bind_path(arena: &mut GraphArena, slot: usize, mut path: Vec<Point>) {
    if arena.ordered_graph.edges[slot].reversed_for_layout {
        path.reverse();
    }
    arena.edge_routes.insert(slot, path);
}

fn preserve(
    board: &Board<'_>,
    before: &BoardEdge,
    [from, to]: [[f64; 4]; 2],
) -> Option<Vec<Point>> {
    let [old_from, old_to] = before.endpoints.map(|node| board.nodes[node].body);
    if old_from[2..] != from[2..]
        || old_to[2..] != to[2..]
        || !port_touches(old_from, *before.path.first()?)
        || !port_touches(old_to, *before.path.last()?)
    {
        return None;
    }
    let dx = from[0] - old_from[0];
    let dy = from[1] - old_from[1];
    if dx != to[0] - old_to[0]
        || dy != to[1] - old_to[1]
        || dx != from[0].trunc() - old_from[0].trunc()
        || dy != from[1].trunc() - old_from[1].trunc()
        || dx != to[0].trunc() - old_to[0].trunc()
        || dy != to[1].trunc() - old_to[1].trunc()
    {
        return None;
    }
    Some(
        before
            .path
            .iter()
            .map(|point| Point {
                x: point.x + dx,
                y: point.y + dy,
            })
            .collect(),
    )
}
