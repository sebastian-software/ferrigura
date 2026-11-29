// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{hierarchy_corridors,hierarchy_fan_clearance}.go.

use super::{GraphArena, Point, ViewId, check_cancel};
use crate::{
    Error,
    geometry::Box,
    layout_graph::{
        geometry::{boxes_overlap, segment_intersects_box},
        route_port::is_u_shaped,
    },
    limits::Cancellation,
    simplify::same_direction,
};

use super::super::{
    MAX_ROUTE_STAGE_WORK, SourceRouteGuard,
    mutation::{PendingRouteStage, RouteMutations},
    shortcut::{length, orthogonal},
};

mod crowded_tree;
mod detours;
mod fan;
mod ordinary_fan;
mod ordinary_labels;
#[cfg(test)]
mod rollback_tests;

const STAGE: &str = "RefineHierarchyCorridors";
const SPACING: f64 = 40.0;
const EPSILON: f64 = 1e-6;
const MARKER_PITCH: f64 = 16.0;
const CORNER_RADIUS: f64 = 10.0;

impl GraphArena {
    pub(super) fn refine_source_hierarchy_corridors(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.refine_hierarchy_corridors_with(view, cancellation, Self::refine_live_corridors)
    }

    fn refine_hierarchy_corridors_with<'a>(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'a>,
        run: impl FnOnce(&mut Self, ViewId, &mut SourceRouteGuard<'a>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        check_cancel(cancellation)?;
        if self.shortcut_input_too_large(view)
            || !self
                .view(view)
                .edges
                .iter()
                .any(|&edge| self.selected_corridor_edge(edge))
        {
            return check_cancel(cancellation);
        }
        self.run_optional_selected_route_stage(view, STAGE, cancellation, false, &[], run)
    }

    fn run_optional_selected_route_stage<'a>(
        &mut self,
        view: ViewId,
        stage: &'static str,
        cancellation: Cancellation<'a>,
        poll_on_limit: bool,
        extra: &[usize],
        run: impl FnOnce(&mut Self, ViewId, &mut SourceRouteGuard<'a>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.validate_source_view(view, cancellation, stage)
            .map_err(super::super::super::preflight::PreflightError::into_layout_error)?;
        let mut work = SourceRouteGuard::new(cancellation, MAX_ROUTE_STAGE_WORK)?;
        let result = self
            .validate_source_route_geometry(view, extra, &mut work)
            .and_then(|()| {
                self.source_route_transaction(view, extra, &mut work, |arena, work| {
                    run(arena, view, work)
                })
            });
        if result == Err(Error::WorkLimit) && work.limit_refused() {
            return if poll_on_limit {
                check_cancel(cancellation)
            } else {
                Ok(())
            };
        }
        result
    }

    fn refine_live_corridors(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let Some(env) = FanObstacles::new(self, view, work)? else {
            return Ok(());
        };
        for index in 0..self.view(view).edges.len() {
            work.step()?;
            let edge = self.view(view).edges[index];
            if !self.selected_corridor_edge(edge) {
                continue;
            }
            let record = &self.ordered_graph.edges[edge];
            if self.node_to_tree(view).is_some_and(|trees| {
                trees.contains_key(&record.from) || trees.contains_key(&record.to)
            }) {
                continue;
            }
            let before = self.selected_route(edge);
            let candidates = if before.len() == 3 {
                self.shorten_shared_exit(edge, work)?.into_iter().collect()
            } else if is_u_shaped(before) {
                self.contract_exterior_lane(view, before, work)?
                    .into_iter()
                    .collect()
            } else {
                self.straight_hierarchy_lanes(edge)?
            };
            for points in candidates {
                let last = points.len() - 1;
                let old_last = before.len() - 1;
                if !orthogonal(&points)
                    || length(&points) >= length(before) - EPSILON
                    || !same_direction(before[0], before[1], points[0], points[1])
                    || !same_direction(
                        before[old_last - 1],
                        before[old_last],
                        points[last - 1],
                        points[last],
                    )
                    || !self.shortcut_geometry_safe_with_ports(
                        view,
                        edge,
                        &points,
                        &env.labels,
                        false,
                        work,
                    )?
                    || !env.clear_hierarchy_corridor(self, edge, &points, work)?
                {
                    continue;
                }
                self.edge_routes.insert(edge, points);
                #[cfg(test)]
                work.notify_route_write(edge);
                break;
            }
        }
        Ok(())
    }

    fn straight_hierarchy_lanes(&self, edge: usize) -> Result<Vec<Vec<Point>>, Error> {
        let [p, second, _, q] = self.selected_route(edge) else {
            return Ok(Vec::new());
        };
        let record = &self.ordered_graph.edges[edge];
        let x_axis = p.x == second.x;
        let from = self.node_box(record.from)?.ok_or(Error::InvalidGraph)?;
        let to = self.node_box(record.to)?.ok_or(Error::InvalidGraph)?;
        let ([a, b], [c, d]) = (side_span(from, x_axis), side_span(to, x_axis));
        let (lo, hi) = (a.max(c), b.min(d));
        if lo >= hi {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        for lane in [
            coordinate(*p, x_axis),
            coordinate(*q, x_axis),
            ((lo + hi) / 2.0).round(),
        ] {
            if self.corridor_sliding_port(record.from, *p, x_axis, lane)?
                && self.corridor_sliding_port(record.to, *q, x_axis, lane)?
            {
                result.push(vec![
                    at_coordinate(*p, x_axis, lane),
                    at_coordinate(*q, x_axis, lane),
                ]);
            }
        }
        Ok(result)
    }

    fn contract_exterior_lane(
        &self,
        view: ViewId,
        points: &[Point],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Vec<Point>>, Error> {
        let [a, b, c, d] = points else {
            return Ok(None);
        };
        let x_axis = a.x != b.x;
        let position = coordinate(*b, x_axis);
        let sign = 1.0_f64.copysign(position - coordinate(*a, x_axis));
        let (u, v) = (coordinate(*b, !x_axis), coordinate(*c, !x_axis));
        let mut outer = f64::NEG_INFINITY;
        for &node in &self.view(view).nodes {
            work.step()?;
            let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
            let [lo, hi] = side_span(body, !x_axis);
            if lo > u.max(v) || hi < u.min(v) {
                continue;
            }
            let [lo, hi] = side_span(body, x_axis);
            outer = outer.max((sign * lo).max(sign * hi));
        }
        let lane = sign * (outer + SPACING);
        if lane.is_infinite() || sign * (position - lane) <= EPSILON {
            return Ok(None);
        }
        Ok(Some(vec![
            *a,
            at_coordinate(*b, x_axis, lane),
            at_coordinate(*c, x_axis, lane),
            *d,
        ]))
    }

    fn shorten_shared_exit(
        &self,
        edge: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Vec<Point>>, Error> {
        let record = &self.ordered_graph.edges[edge];
        let points = self.selected_route(edge);
        let [first, turn, last] = points else {
            return Ok(None);
        };
        let initial_length = length(&points[..2]);
        if self.source_arrowhead_for_lane(edge, 0) != "none" || initial_length < SPACING {
            return Ok(None);
        }
        let mut sharing = false;
        for &other in &self.ordered_graph.nodes[record.from].incident_edges {
            work.step()?;
            if other == edge {
                continue;
            }
            let side = &self.ordered_graph.edges[other];
            let path = self.selected_route(other);
            if side.to == record.from && path.last() == Some(first) {
                return Ok(None);
            }
            if side.from != record.from || path.first() != Some(first) {
                continue;
            }
            if sharing
                || side.to == record.to
                || side.from == side.to
                || self.source_arrowhead_for_lane(other, 0) != "none"
                || !same_direction(*first, *turn, path[0], path[1])
                || length(&path[..2]) <= initial_length
            {
                return Ok(None);
            }
            sharing = true;
        }
        if !sharing {
            return Ok(None);
        }
        let x_axis = first.x == turn.x;
        let lane = coordinate(*first, x_axis)
            + SPACING.copysign(coordinate(*last, x_axis) - coordinate(*turn, x_axis));
        if !self.corridor_sliding_port(record.from, *first, x_axis, lane)? {
            return Ok(None);
        }
        Ok(Some(vec![
            at_coordinate(*first, x_axis, lane),
            at_coordinate(*turn, x_axis, lane),
            *last,
        ]))
    }

    fn corridor_sliding_port(
        &self,
        node: usize,
        point: Point,
        x_axis: bool,
        position: f64,
    ) -> Result<bool, Error> {
        if !self.automatic_hierarchy_face(node) {
            return Ok(false);
        }
        let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
        let [lo, hi] = side_span(body, x_axis);
        let faces = side_span(body, !x_axis);
        Ok(faces.contains(&coordinate(point, !x_axis))
            && position >= lo + MARKER_PITCH / 2.0
            && position <= hi - MARKER_PITCH / 2.0)
    }

    fn automatic_hierarchy_face(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        let decoration = &self.ordered_graph.nodes[node].packing_decoration;
        state.hierarchy.is_some()
            && !state.is_container
            && !state.invisible
            && !decoration.is_3d
            && !decoration.is_multiple
            && self.selected_rectangular_kind(node)
    }

    fn source_arrowhead_for_lane(&self, edge: usize, endpoint: usize) -> &str {
        self.edge_arrowheads.get(&edge).map_or_else(
            || {
                let record = &self.ordered_graph.edges[edge];
                if [record.source_arrow, record.target_arrow][endpoint] {
                    "triangle"
                } else {
                    "none"
                }
            },
            |arrowheads| arrowheads[endpoint].as_str(),
        )
    }

    fn hierarchy_marker_box(
        &self,
        edge: usize,
        endpoint: usize,
        [tip, next]: [Point; 2],
    ) -> Result<Option<Box>, ()> {
        let non_default = self
            .edge_route_metadata
            .get(&edge)
            .and_then(|metadata| metadata.appearance.stroke_width.as_deref())
            .map_or_else(
                || {
                    self.source_edge_stroke_width(edge)
                        .is_some_and(|width| width != 2)
                },
                |width| width != "2",
            );
        if non_default {
            return Err(());
        }
        match self.source_arrowhead_for_lane(edge, endpoint) {
            "" | "none" => return Ok(None),
            "triangle" => {}
            _ => return Err(()),
        }
        let (dx, dy) = (next.x - tip.x, next.y - tip.y);
        let mut top_left = tip;
        if dx == 0.0 && dy != 0.0 {
            top_left.x -= MARKER_PITCH / 2.0;
            if dy < 0.0 {
                top_left.y -= MARKER_PITCH;
            }
        } else if dy == 0.0 && dx != 0.0 {
            top_left.y -= MARKER_PITCH / 2.0;
            if dx < 0.0 {
                top_left.x -= MARKER_PITCH;
            }
        } else {
            return Err(());
        }
        Ok(Some(Box {
            x: top_left.x,
            y: top_left.y,
            width: MARKER_PITCH,
            height: MARKER_PITCH,
        }))
    }
}

fn coordinate(point: Point, x_axis: bool) -> f64 {
    if x_axis { point.x } else { point.y }
}

fn at_coordinate(mut point: Point, x_axis: bool, value: f64) -> Point {
    if x_axis {
        point.x = value;
    } else {
        point.y = value;
    }
    point
}

fn side_span(body: Box, x_axis: bool) -> [f64; 2] {
    if x_axis {
        [body.x, body.right()]
    } else {
        [body.y, body.bottom()]
    }
}

fn endpoints(points: &[Point]) -> [[Point; 2]; 2] {
    let last = points.len() - 1;
    [[points[0], points[1]], [points[last], points[last - 1]]]
}

struct FanObstacles {
    view: ViewId,
    labels: std::rc::Rc<[Box]>,
    obstacle_nodes: Option<Vec<usize>>,
    obstacle_edges: Option<std::rc::Rc<[usize]>>,
}

impl FanObstacles {
    fn new(
        arena: &mut GraphArena,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Self>, Error> {
        for &edge in &arena.view(view).edges {
            work.step()?;
            let record = &arena.ordered_graph.edges[edge];
            let route = arena.selected_route(edge);
            if record.from == record.to
                || record.is_curve
                || !orthogonal(route)
                || record
                    .border_radius
                    .as_deref()
                    .is_some_and(|value| value != "10")
            {
                return Ok(None);
            }
            for (endpoint, points) in endpoints(route).into_iter().enumerate() {
                if arena.hierarchy_marker_box(edge, endpoint, points).is_err() {
                    return Ok(None);
                }
            }
        }
        let snapshot = RouteMutations::capture(arena, view, &[], work)?;
        let closed = snapshot.channel_inventory_is_closed(arena, work);
        drop(PendingRouteStage::new(arena, snapshot));
        if !closed? {
            return Ok(None);
        }
        let labels = arena.shortcut_label_boxes_with_paint(view, true, work)?;
        Ok(Some(Self {
            view,
            labels: labels.into(),
            obstacle_nodes: None,
            obstacle_edges: None,
        }))
    }

    fn with_obstacles(&self, nodes: Vec<usize>) -> Self {
        Self {
            view: self.view,
            labels: self.labels.clone(),
            obstacle_nodes: Some(nodes),
            obstacle_edges: self.obstacle_edges.clone(),
        }
    }

    fn with_edges(&self, edges: Vec<usize>) -> Self {
        Self {
            view: self.view,
            labels: self.labels.clone(),
            obstacle_nodes: self.obstacle_nodes.clone(),
            obstacle_edges: Some(edges.into()),
        }
    }

    fn edges<'a>(&'a self, arena: &'a GraphArena) -> &'a [usize] {
        self.obstacle_edges
            .as_deref()
            .unwrap_or(&arena.view(self.view).edges)
    }

    fn nodes<'a>(&'a self, arena: &'a GraphArena) -> &'a [usize] {
        self.obstacle_nodes
            .as_deref()
            .unwrap_or(&arena.view(self.view).nodes)
    }

    fn clear_hierarchy_corridor(
        &self,
        arena: &GraphArena,
        edge: usize,
        points: &[Point],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let record = &arena.ordered_graph.edges[edge];
        let nodes = [record.from, record.to];
        let old = endpoints(arena.selected_route(edge));
        for (endpoint, pair) in endpoints(points).into_iter().enumerate() {
            if old[endpoint][0] == pair[0] {
                continue;
            }
            let Ok(marker) = arena.hierarchy_marker_box(edge, endpoint, pair) else {
                return Ok(false);
            };
            if let Some(marker) = marker
                && !self.clear(arena, marker, nodes[endpoint], None, &[edge], work)?
            {
                return Ok(false);
            }
        }
        for (i, leg) in points.windows(2).enumerate() {
            let [a, b] = [leg[0], leg[1]];
            let strip = shaft_box(a, b);
            if !self.clear(arena, strip, nodes[0], Some(nodes[1]), &[edge], work)? {
                return Ok(false);
            }
            if let Some(corner) = fan_corner_box(points, i + 1)
                && !self.clear(arena, corner, nodes[0], Some(nodes[1]), &[edge], work)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn clear(
        &self,
        arena: &GraphArena,
        strip: Box,
        node: usize,
        other: Option<usize>,
        ignore: &[usize],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        for &candidate in self.nodes(arena) {
            work.step()?;
            let body = arena.node_box(candidate)?.ok_or(Error::InvalidGraph)?;
            if node == candidate || other == Some(candidate) || !boxes_overlap(body, strip, 0.0) {
                continue;
            }
            if arena.node_state[candidate].is_container
                && arena.is_descendant_of(node, candidate)
                && other.is_none_or(|other| arena.is_descendant_of(other, candidate))
                && strip.x > body.x
                && strip.y > body.y
                && strip.right() < body.right()
                && strip.bottom() < body.bottom()
            {
                continue;
            }
            return Ok(false);
        }
        for &label in self.labels.iter() {
            work.step()?;
            if boxes_overlap(label, strip, 0.0) {
                return Ok(false);
            }
        }
        let limits = Some([side_span(strip, true), side_span(strip, false)]);
        for &edge in self.edges(arena) {
            let route = arena.selected_route(edge);
            work.add((route.len() + 2) as u64)?;
            if ignore.contains(&edge) {
                continue;
            }
            for (i, pair) in route.windows(2).enumerate() {
                if segment_intersects_box(Some(pair[0]), Some(pair[1]), limits)
                    || fan_corner_box(route, i + 1)
                        .is_some_and(|corner| boxes_overlap(corner, strip, 0.0))
                {
                    return Ok(false);
                }
            }
            for (endpoint, points) in endpoints(route).into_iter().enumerate() {
                if arena
                    .hierarchy_marker_box(edge, endpoint, points)
                    .ok()
                    .flatten()
                    .is_some_and(|marker| boxes_overlap(marker, strip, 0.0))
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn fan_corner_box(points: &[Point], index: usize) -> Option<Box> {
    if index == 0 || index + 1 >= points.len() {
        return None;
    }
    let [previous, corner, next] = [points[index - 1], points[index], points[index + 1]];
    if previous.x == next.x || previous.y == next.y {
        return None;
    }
    let short_before = index > 1 && length(&points[index - 1..=index]) < 2.0 * CORNER_RADIUS;
    let short_after =
        index + 2 < points.len() && length(&points[index..=index + 1]) < 2.0 * CORNER_RADIUS;
    if short_before || short_after {
        return Some(Box {
            x: corner.x - CORNER_RADIUS - 1.0,
            y: corner.y - CORNER_RADIUS - 1.0,
            width: 2.0 * CORNER_RADIUS + 2.0,
            height: 2.0 * CORNER_RADIUS + 2.0,
        });
    }
    let x = if previous.x < corner.x || next.x < corner.x {
        corner.x - CORNER_RADIUS
    } else {
        corner.x
    };
    let y = if previous.y < corner.y || next.y < corner.y {
        corner.y - CORNER_RADIUS
    } else {
        corner.y
    };
    Some(Box {
        x: x - 1.0,
        y: y - 1.0,
        width: CORNER_RADIUS + 2.0,
        height: CORNER_RADIUS + 2.0,
    })
}

fn shaft_box(a: Point, b: Point) -> Box {
    Box {
        x: a.x.min(b.x) - 1.0,
        y: a.y.min(b.y) - 1.0,
        width: (a.x - b.x).abs() + 2.0,
        height: (a.y - b.y).abs() + 2.0,
    }
}
