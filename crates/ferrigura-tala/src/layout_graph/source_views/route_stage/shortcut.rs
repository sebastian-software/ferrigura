// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/shortcut_routes.go.

use super::{
    GraphArena, MAX_ROUTE_STAGE_WORK, SourceRouteGuard, ViewId,
    mutation::{PendingRouteStage, RouteMutations},
};
use crate::{
    Error, Point, limits::Cancellation, quality::EVALUATION_LIMIT, simplify::same_direction,
};

mod clearance;
mod contacts;
pub(super) use contacts::segments_meet as shortcut_segments_meet;
mod labels;

#[cfg(test)]
mod tests;

pub(super) const STAGE: &str = "ShortcutEdgeRoutes";
const MAX_INPUT: usize = 256;
const MAX_ROUTE: usize = 32;
const EPSILON: f64 = 1e-6;
const SPACING: f64 = 40.0;

impl GraphArena {
    pub(crate) fn shortcut_source_edge_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        if !self.shortcut_admitted(view, cancellation)? {
            return Ok(());
        }
        self.validate_source_view(view, cancellation, STAGE)
            .map_err(super::super::preflight::PreflightError::into_layout_error)?;
        let mut work = SourceRouteGuard::new(cancellation, MAX_ROUTE_STAGE_WORK)?;
        let result = self
            .validate_source_route_geometry(view, &[], &mut work)
            .and_then(|()| {
                self.source_route_transaction(view, &[], &mut work, |arena, work| {
                    arena.shortcut_live_routes(view, work)
                })
            });
        if work.limit_refused() && result == Err(Error::WorkLimit) {
            return Ok(());
        }
        result
    }

    pub(super) fn shortcut_admitted(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        if cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        if self.shortcut_input_too_large(view) {
            return match cancellation.reason() {
                Some(_) => Err(Error::Cancelled),
                None => Ok(false),
            };
        }
        Ok(true)
    }

    pub(super) fn shortcut_input_too_large(&self, view: ViewId) -> bool {
        let graph = self.view(view);
        if graph.nodes.len() > MAX_INPUT || graph.edges.len() > MAX_INPUT {
            return true;
        }
        let mut remaining = MAX_INPUT;
        for &edge in &graph.edges {
            let count = self.shortcut_points(edge).len();
            if count > remaining {
                return true;
            }
            remaining -= count;
        }
        false
    }

    pub(super) fn shortcut_live_routes(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut labels = None;
        let mut inventory_checked = false;
        for index in 0..self.view(view).edges.len() {
            work.step()?;
            let edge = self.view(view).edges[index];
            if !self.shortcut_target(view, edge) {
                continue;
            }
            let mut unsupported = false;
            for &other in &self.view(view).edges {
                work.step()?;
                unsupported |= self.ordered_graph.edges[other].is_curve
                    || !orthogonal(self.shortcut_points(other));
            }
            if unsupported {
                return Ok(());
            }
            let labels = match labels.as_ref() {
                Some(boxes) => boxes,
                None => labels.insert(self.shortcut_label_boxes(view, work)?),
            };
            let Some(best) = self.find_shortcut(view, edge, labels, work)? else {
                continue;
            };
            if !inventory_checked {
                let snapshot = RouteMutations::capture(self, view, &[], work)?;
                let closed = snapshot.channel_inventory_is_closed(self, work);
                // The inspection itself never changes geometry or a route backing.
                drop(PendingRouteStage::new(self, snapshot));
                if !closed? {
                    return Ok(());
                }
                inventory_checked = true;
            }
            self.install_shortcut(view, edge, best, work)?;
        }
        Ok(())
    }

    fn shortcut_target(&self, view: ViewId, slot: usize) -> bool {
        let edge = &self.ordered_graph.edges[slot];
        if self.shortcut_edge_invisible(slot)
            || edge.is_curve
            || edge.from == edge.to
            || self
                .node_to_tree(view)
                .is_some_and(|trees| trees.contains_key(&edge.from) || trees.contains_key(&edge.to))
            || edge.label.is_some()
            || self.source_has_route_captions(slot)
        {
            return false;
        }
        let points = self.shortcut_points(slot);
        (5..=MAX_ROUTE).contains(&points.len()) && orthogonal(points)
    }

    fn find_shortcut(
        &self,
        view: ViewId,
        edge: usize,
        labels: &[crate::geometry::Box],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Vec<Point>>, Error> {
        let points = self.shortcut_points(edge);
        let original_length = length(points);
        let original_bends = bends(points);
        let mut best = None;
        let (mut best_length, mut best_bends) = (original_length, original_bends);
        for start in 0..points.len() - 3 {
            for end in start + 3..points.len() {
                for horizontal in [true, false] {
                    work.add(points.len() as u64)?;
                    let candidate = replace_subchain(points, start, end, horizontal);
                    let candidate_length = length(&candidate);
                    let candidate_bends = bends(&candidate);
                    if candidate_bends >= original_bends
                        || candidate_bends > best_bends
                        || candidate_length > original_length + EPSILON
                        || (candidate_bends == best_bends
                            && candidate_length >= best_length - EPSILON)
                        || !orthogonal(&candidate)
                    {
                        continue;
                    }
                    if self.shortcut_geometry_safe(view, edge, &candidate, labels, work)? {
                        best = Some(candidate);
                        best_length = candidate_length;
                        best_bends = candidate_bends;
                    }
                }
            }
        }
        Ok(best)
    }

    fn install_shortcut(
        &mut self,
        view: ViewId,
        edge: usize,
        replacement: Vec<Point>,
        work: &SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let before =
            self.source_inspect(view, work.cancellation, EVALUATION_LIMIT as i64, |_| {})?;
        let original = self
            .edge_routes
            .insert(edge, replacement)
            .ok_or(Error::InvalidGraph)?;
        let after =
            self.source_inspect(view, work.cancellation, EVALUATION_LIMIT as i64, |_| {})?;
        if after.route_obstructions > before.route_obstructions
            || after.crossings > before.crossings
            || after.text_occlusions > before.text_occlusions
            || after.route_length > before.route_length + EPSILON
        {
            self.edge_routes.insert(edge, original);
        }
        Ok(())
    }

    fn shortcut_points(&self, edge: usize) -> &[Point] {
        self.edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice())
    }

    fn shortcut_edge_invisible(&self, edge: usize) -> bool {
        self.sequence_edge_facts
            .get(&edge)
            .is_some_and(|edge| edge.invisible)
    }
}

pub(super) fn orthogonal(points: &[Point]) -> bool {
    points.len() >= 2
        && points
            .iter()
            .all(|point| point.x.is_finite() && point.y.is_finite())
        && points
            .windows(2)
            .all(|pair| pair[0] != pair[1] && (pair[0].x == pair[1].x || pair[0].y == pair[1].y))
        && points.windows(3).all(|turn| {
            let (a, b, c) = (turn[0], turn[1], turn[2]);
            same_direction(a, b, b, c) || (a.x != c.x && a.y != c.y)
        })
}

pub(super) fn length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|pair| segment_length(pair[0], pair[1]))
        .sum()
}

fn segment_length(a: Point, b: Point) -> f64 {
    (b.x - a.x).abs() + (b.y - a.y).abs()
}

pub(super) fn bends(points: &[Point]) -> usize {
    points
        .windows(3)
        .filter(|turn| {
            let (a, b, c) = (turn[0], turn[1], turn[2]);
            (b.x - a.x) * (c.y - b.y) != (b.y - a.y) * (c.x - b.x)
        })
        .count()
}

fn replace_subchain(points: &[Point], start: usize, end: usize, horizontal: bool) -> Vec<Point> {
    let elbow = if horizontal {
        Point {
            x: points[end].x,
            y: points[start].y,
        }
    } else {
        Point {
            x: points[start].x,
            y: points[end].y,
        }
    };
    let raw = points[..=start]
        .iter()
        .copied()
        .chain(std::iter::once(elbow))
        .chain(points[end..].iter().copied());
    let mut result = Vec::with_capacity(start + 2 + points.len() - end);
    for point in raw {
        if result.last() == Some(&point) {
            continue;
        }
        while let [.., a, b] = result.as_slice() {
            if !same_direction(*a, *b, *b, point) {
                break;
            }
            result.pop();
        }
        result.push(point);
    }
    result
}
