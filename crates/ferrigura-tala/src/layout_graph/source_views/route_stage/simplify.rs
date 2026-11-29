// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/edge_simplify.go.

use super::{GraphArena, SourceRouteGuard, ViewId, go_single_push_route_capacity};
use crate::layout_graph::geometry::source_segments_intersect;
use crate::limits::Cancellation;
use crate::simplify::{enters_box, point_in_box, same_direction, shortened_turn};
use crate::{Error, Point};

#[cfg(test)]
mod tests;

pub(super) const STAGE: &str = "SimplifyEdgeRoutes";

impl GraphArena {
    pub(crate) fn simplify_source_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.run_source_route_stage(view, &[], STAGE, cancellation, |arena, guard| {
            arena.simplify_live_routes(view, guard)
        })
    }

    pub(super) fn simplify_live_routes(
        &mut self,
        view: ViewId,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for index in 0..self.view(view).edges.len() {
            guard.step()?;
            let edge = self.view(view).edges[index];
            while let Some(points) = self.simplify_points(view, edge, guard)? {
                self.edge_routes.insert(edge, points);
                #[cfg(test)]
                guard.notify_route_write(edge);
            }
        }
        Ok(())
    }

    pub(super) fn simplify_points(
        &self,
        view: ViewId,
        edge: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<Vec<Point>>, Error> {
        let points = self
            .edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice());
        if points.len() < 5 {
            guard.step()?;
            return Ok(None);
        }
        let edge_body = &self.ordered_graph.edges[edge];
        let source = self.node_box(edge_body.from)?.ok_or(Error::InvalidGraph)?;
        let target = self.node_box(edge_body.to)?.ok_or(Error::InvalidGraph)?;
        for (start, window) in points.windows(5).enumerate() {
            guard.step()?;
            let [first, second, third, fourth, fifth] =
                [window[0], window[1], window[2], window[3], window[4]];
            let Some(turn) = shortened_turn(first, second, third, fourth, fifth) else {
                continue;
            };
            let mut blocked = start == 0
                && point_in_box(source, first)
                && !same_direction(first, second, first, turn);
            blocked |= start + 5 == points.len()
                && point_in_box(target, fifth)
                && !same_direction(fourth, fifth, turn, fifth);
            for [first, second] in [[first, turn], [turn, fifth]] {
                blocked |= self.simplify_hits_nodes(view, edge, first, second, guard)?;
                blocked |= self.simplify_hits_routes(view, edge, first, second, guard)?;
            }
            if blocked {
                continue;
            }

            for _ in &points[start + 5..] {
                guard.step()?;
            }
            // The pinned Go compiler gives simplifyPoints' one-point
            // literal four stack slots before starting heap growth.
            let capacity = go_single_push_route_capacity(1, points.len() - 2, 4);
            let mut replacement = Vec::with_capacity(capacity);
            replacement.extend_from_slice(&points[..=start]);
            replacement.push(turn);
            replacement.extend_from_slice(&points[start + 4..]);
            return Ok(Some(replacement));
        }
        // simplifyPoints still copies the three trailing points of an
        // unsuccessful scan, charging them even though it discards the copy.
        for _ in 0..3 {
            guard.step()?;
        }
        Ok(None)
    }

    pub(super) fn simplify_hits_nodes(
        &self,
        view: ViewId,
        edge: usize,
        first: Point,
        second: Point,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        self.simplify_hits_nodes_in(&self.view(view).nodes, edge, first, second, guard)
    }

    pub(super) fn simplify_hits_nodes_in(
        &self,
        nodes: &[usize],
        edge: usize,
        first: Point,
        second: Point,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let edge = &self.ordered_graph.edges[edge];
        for &node in nodes {
            guard.step()?;
            let Some(body) = self.node_box(node)? else {
                continue;
            };
            if body.width <= 0.0
                || body.height <= 0.0
                || (node != edge.from
                    && node != edge.to
                    && (self.is_descendant_of(edge.from, node)
                        || self.is_descendant_of(edge.to, node)))
            {
                continue;
            }
            if enters_box(body, first, second) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn simplify_hits_routes(
        &self,
        view: ViewId,
        edge: usize,
        first: Point,
        second: Point,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        for &other in &self.view(view).edges {
            guard.step()?;
            if other == edge {
                continue;
            }
            let points = self
                .edge_routes
                .get(&other)
                .map_or(&[][..], |points| points.as_slice());
            for pair in points.windows(2) {
                guard.step()?;
                if source_segments_intersect(first, second, pair[0], pair[1]) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
