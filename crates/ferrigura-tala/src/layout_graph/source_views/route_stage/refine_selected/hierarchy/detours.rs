// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ordinary_detours.go.

use super::*;
use crate::{
    layout_graph::{
        geometry::source_hypot,
        source_views::route_stage::shortcut::{bends, shortcut_segments_meet},
    },
    ovg_seed::flat_search::SourceFanFace as Face,
};

#[cfg(test)]
mod tests;

const STAGE: &str = "RefineOrdinaryDetours";
const MIN_ARROWHEAD_CLEARANCE: f64 = 20.0;

impl GraphArena {
    pub(in crate::layout_graph::source_views::route_stage::refine_selected) fn refine_source_ordinary_detours(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        if self.shortcut_input_too_large(view)
            || !self
                .view(view)
                .edges
                .iter()
                .any(|&edge| self.selected_detour_edge(edge))
        {
            return check_cancel(cancellation);
        }
        self.run_optional_selected_route_stage(
            view,
            STAGE,
            cancellation,
            true,
            &[],
            Self::refine_live_detours,
        )
    }

    fn refine_live_detours(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let Some(paint) = FanObstacles::new(self, view, work)? else {
            return Ok(());
        };
        for index in 0..self.view(view).edges.len() {
            let edge = self.view(view).edges[index];
            let record = &self.ordered_graph.edges[edge];
            let endpoints = [record.from, record.to];
            if !self.selected_detour_edge(edge)
                || self
                    .node_to_tree(view)
                    .is_some_and(|trees| endpoints.iter().any(|slot| trees.contains_key(slot)))
            {
                continue;
            }
            let changed = if endpoints
                .iter()
                .any(|&node| self.ordered_graph.nodes[node].parent.is_some())
            {
                paint.repair_boundary_detour(self, edge, work)?
            } else {
                paint.repair_crossed_dogleg(self, edge, work)?
            };
            if let Some(path) = changed {
                self.edge_routes.insert(edge, path);
            }
        }
        Ok(())
    }

    fn detour_ports(&self, node: usize, face: Face) -> Result<Vec<Point>, Error> {
        let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
        let shape = self.source_shape_kind(node);
        let ([top, left, bottom, right], _) = shape.source_snap_ports(body.width, body.height, 0);
        let group = match face {
            Face::Top => top,
            Face::Left => left,
            Face::Bottom => bottom,
            Face::Right => right,
        };
        Ok(group
            .values()
            .map(|[x, y]| Point {
                x: body.x + (body.width * x).round(),
                y: body.y + (body.height * y).round(),
            })
            .collect())
    }
}

impl FanObstacles {
    fn repair_boundary_detour(
        &self,
        arena: &GraphArena,
        edge: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Vec<Point>>, Error> {
        let record = &arena.ordered_graph.edges[edge];
        let points = arena.selected_route(edge);
        let nodes = &arena.view(self.view).nodes;
        let mut ancestors = Vec::new();
        let mut obstacles = Vec::new();
        for &node in nodes {
            work.add((1 + 2 * nodes.len()) as u64)?;
            if node != record.from
                && node != record.to
                && arena.node_state[node].is_container
                && (arena.is_descendant_of(record.from, node)
                    || arena.is_descendant_of(record.to, node))
            {
                if arena.node_state[node].invisible
                    || !arena.source_shape_kind(node).is_rectangular()
                {
                    return Ok(None);
                }
                ancestors.push(arena.node_box(node)?.ok_or(Error::InvalidGraph)?);
            } else {
                obstacles.push(node);
            }
        }
        let Some(before) = ancestors
            .iter()
            .map(|&body| wall_transitions(points, body))
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(None);
        };
        let paint = self.with_obstacles(obstacles);
        let old_length = length(points);
        for (index, (&ancestor, &count)) in ancestors.iter().zip(&before).enumerate() {
            if count < 2 {
                continue;
            }
            for j in 1..points.len() - 2 {
                let [p, q] = [points[j], points[j + 1]];
                let x_axis = p.x == q.x;
                let [lo, hi] = side_span(ancestor, x_axis);
                let lane = coordinate(p, x_axis);
                if lo <= lane && lane <= hi {
                    continue;
                }
                work.add((1 + paint.nodes(arena).len() + self.labels.len()) as u64)?;
                let bands = paint.detour_bands(arena, p, q, ancestor, x_axis)?;
                for band in bands.windows(2) {
                    work.add((1 + ancestors.len() * points.len()) as u64)?;
                    if (band[1] - band[0]).abs() < MARKER_PITCH {
                        continue;
                    }
                    let mid = ((band[1] + band[0]) / 2.0).round();
                    let mut candidate = points.to_vec();
                    candidate[j] = at_coordinate(p, x_axis, mid);
                    candidate[j + 1] = at_coordinate(q, x_axis, mid);
                    if !orthogonal(&candidate) || length(&candidate) >= old_length {
                        continue;
                    }
                    let improved =
                        ancestors
                            .iter()
                            .zip(&before)
                            .enumerate()
                            .all(|(at, (&body, &old))| {
                                wall_transitions(&candidate, body).is_some_and(|crossings| {
                                    crossings <= old && (at != index || crossings < old)
                                })
                            });
                    if improved && paint.detour_clear(arena, edge, &candidate, true, work)? {
                        return Ok(Some(candidate));
                    }
                }
            }
        }
        Ok(None)
    }

    fn detour_bands(
        &self,
        arena: &GraphArena,
        p: Point,
        q: Point,
        body: Box,
        x_axis: bool,
    ) -> Result<Vec<f64>, Error> {
        let [lo, hi] = side_span(body, x_axis);
        let (a, b) = (coordinate(p, !x_axis), coordinate(q, !x_axis));
        let mut bands = vec![lo, hi];
        let mut add_box = |body| {
            let [l, r] = side_span(body, !x_axis);
            if a.min(b) <= r && l <= a.max(b) {
                let [l, r] = side_span(body, x_axis);
                bands.extend([hi.min(lo.max(l)), hi.min(lo.max(r))]);
            }
        };
        for &node in self.nodes(arena) {
            add_box(arena.node_box(node)?.ok_or(Error::InvalidGraph)?);
        }
        for &label in self.labels.iter() {
            add_box(label);
        }
        bands.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        bands.dedup_by(|a, b| *a == *b);
        if coordinate(p, x_axis) > hi {
            bands.reverse();
        }
        Ok(bands)
    }

    fn repair_crossed_dogleg(
        &self,
        arena: &GraphArena,
        edge: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Vec<Point>>, Error> {
        let record = &arena.ordered_graph.edges[edge];
        let endpoints = [record.from, record.to];
        let points = arena.selected_route(edge);
        if points.len() != 4
            || bends(points) != 2
            || record.source_arrow
            || record.target_arrow
            || endpoints.into_iter().any(|node| {
                arena.node_state[node].is_container || !arena.selected_ordinary_rectangle(node)
            })
        {
            return Ok(None);
        }
        let mut crossed = 0;
        for &other in &arena.view(self.view).edges {
            let other_points = arena.selected_route(other);
            work.add((points.len() * other_points.len()) as u64)?;
            let another = &arena.ordered_graph.edges[other];
            if arena.selected_edge_invisible(other)
                || other == edge
                || endpoints.contains(&another.from)
                || endpoints.contains(&another.to)
            {
                continue;
            }
            if cross_on_straight_runs(points, other_points) {
                crossed += 1;
            }
        }
        if crossed < 2 {
            return Ok(None);
        }
        let mut best = None;
        let old_length = length(points);
        let mut best_length = old_length + (2.0 * SPACING).min(old_length / 3.0);
        for face in [Face::Left, Face::Right, Face::Top, Face::Bottom] {
            let x_axis = matches!(face, Face::Left | Face::Right);
            let [mut lo, mut hi] = side_span(
                arena.node_box(record.from)?.ok_or(Error::InvalidGraph)?,
                x_axis,
            );
            for &node in self.nodes(arena) {
                let [l, r] = side_span(arena.node_box(node)?.ok_or(Error::InvalidGraph)?, x_axis);
                lo = lo.min(l);
                hi = hi.max(r);
            }
            let lane = if matches!(face, Face::Left | Face::Top) {
                lo - SPACING / 2.0
            } else {
                hi + SPACING / 2.0
            };
            let from = arena.detour_ports(record.from, face)?;
            let to = arena.detour_ports(record.to, face)?;
            for p in from {
                for &q in &to {
                    let path = vec![
                        p,
                        at_coordinate(p, x_axis, lane),
                        at_coordinate(q, x_axis, lane),
                        q,
                    ];
                    let distance = length(&path);
                    if orthogonal(&path)
                        && distance < best_length
                        && self.detour_clear(arena, edge, &path, false, work)?
                    {
                        best = Some(path);
                        best_length = distance;
                    }
                }
            }
        }
        Ok(best)
    }

    fn detour_clear(
        &self,
        arena: &GraphArena,
        edge: usize,
        candidate: &[Point],
        fixed: bool,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let original = arena.selected_route(edge);
        let before = endpoints(original);
        for (slot, [a, b]) in endpoints(candidate).into_iter().enumerate() {
            if arena.has_lane_arrow(edge, slot) {
                let [c, d] = before[slot];
                let old = source_hypot(c.x - d.x, c.y - d.y);
                if source_hypot(a.x - b.x, a.y - b.y) < MIN_ARROWHEAD_CLEARANCE.min(old) {
                    return Ok(false);
                }
            }
        }
        for (i, leg) in candidate.windows(2).enumerate() {
            for other in candidate[i + 2..].windows(2) {
                if shortcut_segments_meet(leg, other) {
                    return Ok(false);
                }
            }
        }
        if !arena.changed_shortcut_route_is_clear(
            self.nodes(arena),
            edge,
            original,
            candidate,
            fixed,
            work,
        )? {
            return Ok(false);
        }
        self.clear_hierarchy_corridor(arena, edge, candidate, work)
    }
}

fn wall_transitions(points: &[Point], body: Box) -> Option<usize> {
    let mut count = 0;
    for leg in points.windows(2) {
        let [a, b] = [leg[0], leg[1]];
        let horizontal = a.y == b.y;
        let [lo, hi] = side_span(body, horizontal);
        let [near, far] = side_span(body, !horizontal);
        let track = coordinate(a, !horizontal);
        let (a, b) = (coordinate(a, horizontal), coordinate(b, horizontal));
        let (start, end) = (a.min(b), a.max(b));
        if track < near || track > far || end < lo || start > hi {
            continue;
        }
        if track == near || track == far || start == lo || end == lo || start == hi || end == hi {
            return None;
        }
        count += usize::from(start < lo && lo < end) + usize::from(start < hi && hi < end);
    }
    Some(count)
}

fn cross_on_straight_runs(first: &[Point], second: &[Point]) -> bool {
    const CLEARANCE: f64 = 2.0 * CORNER_RADIUS;
    for one in first.windows(2) {
        for two in second.windows(2) {
            let mut a = one;
            let mut b = two;
            let vertical = a[0].x == a[1].x;
            if vertical == (b[0].x == b[1].x) {
                continue;
            }
            if vertical {
                std::mem::swap(&mut a, &mut b);
            }
            let [a, c] = [a[0], a[1]];
            let [b, d] = [b[0], b[1]];
            if a.x.min(c.x) + CLEARANCE < b.x
                && b.x < a.x.max(c.x) - CLEARANCE
                && b.y.min(d.y) + CLEARANCE < a.y
                && a.y < b.y.max(d.y) - CLEARANCE
            {
                return true;
            }
        }
    }
    false
}
