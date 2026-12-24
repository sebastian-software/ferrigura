// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{postprocess,balance_route_guard,port_interior_balance}.go.

use super::{
    Error, GraphArena, SourceRouteGuard, ViewId,
    mutation::{PendingRouteStage, RouteMutations},
};
use crate::fast_hash::FastHashSet;
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;
use crate::{Point, quality::EVALUATION_LIMIT};

mod axis;
mod reversal;

pub(super) const STAGE: &str = "BalanceEdgeSegments";

impl GraphArena {
    pub(crate) fn balance_source_edge_segments(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.run_source_route_stage(view, &[], STAGE, cancellation, |arena, guard| {
            arena.balance_live_edge_segments(view, guard)
        })
    }

    pub(super) fn balance_live_edge_segments(
        &mut self,
        view: ViewId,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut regular = Vec::new();
        let mut special = Vec::new();
        for &edge in &self.view(view).edges {
            guard.step()?;
            let route = self.balance_points(edge);
            let [first, .., last] = route else {
                return Err(Error::InvalidGraph);
            };
            let body = &self.ordered_graph.edges[edge];
            if self.has_fixed_balancing_ports(edge)
                || self.touches_balance_tree(view, edge)
                || body.from == body.to
                || (first.x - last.x).abs() == 1.0
                || (first.y - last.y).abs() == 1.0
            {
                special.push(edge);
            } else {
                regular.push(edge);
            }
        }
        self.balance_regular_edges(view, &regular, &special, guard)?;
        self.balance_fixed_interiors(view, guard)
    }

    pub(super) fn balance_regular_edges(
        &mut self,
        view: ViewId,
        regular: &[usize],
        special: &[usize],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut approaches = FastHashSet::default();
        for &edge in regular {
            guard.step()?;
            if self.has_fixed_balancing_ports(edge) {
                let length = self.balance_points(edge).len();
                approaches.extend([0, 1, length - 2, length - 1].map(|index| (edge, index)));
            }
        }
        for direction in [axis::Axis::X, axis::Axis::Y] {
            axis::BalanceAxis::new(self, view, direction, regular, special, &approaches, guard)?
                .balance(guard)?;
        }
        for &slot in regular {
            let route = self.balance_points(slot);
            if let [first, .., _] = route {
                let mut points = Vec::with_capacity(route.len());
                points.push(*first);
                for pair in route.windows(2) {
                    guard.step()?;
                    if pair[0] != pair[1] {
                        points.push(pair[1]);
                    }
                }
                if let [first] = points.as_slice() {
                    points.push(Point {
                        x: first.x + 1.0,
                        y: first.y,
                    });
                }
                self.edge_routes.insert(slot, points);
                #[cfg(test)]
                guard.notify_route_write(slot);
            } else {
                guard.step()?;
            }
        }
        Ok(())
    }

    fn balance_fixed_interiors(
        &mut self,
        view: ViewId,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut selected = Vec::new();
        let mut locked = Vec::new();
        for &edge in &self.view(view).edges {
            guard.step()?;
            let body = &self.ordered_graph.edges[edge];
            if self.has_fixed_balancing_ports(edge)
                && !body.is_curve
                && body.from != body.to
                && !self.touches_balance_tree(view, edge)
                && self.balance_points(edge).len() >= 6
            {
                selected.push(edge);
            } else {
                locked.push(edge);
            }
        }
        if selected.is_empty() {
            return Ok(());
        }

        let cancellation = guard.cancellation;
        let inspect = |arena: &Self| {
            arena.source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})
        };
        let before_metrics = inspect(self)?;
        let snapshot = RouteMutations::capture(self, view, &[], guard)?;
        let mut pending = PendingRouteStage::new(self, snapshot);
        let arena = pending.arena();
        let mut before = Vec::with_capacity(selected.len());
        for &edge in &selected {
            let route = arena.balance_points(edge);
            guard.add(route.len() as u64 + 1)?;
            before.push(route.to_vec());
        }
        arena.balance_regular_edges(view, &selected, &locked, guard)?;
        for (&edge, points) in selected.iter().zip(&before) {
            if !arena.fixed_interior_clear(view, edge, points, guard)? {
                return Ok(());
            }
        }
        let after = inspect(arena)?;
        if after.route_obstructions <= before_metrics.route_obstructions
            && after.crossings <= before_metrics.crossings
            && after.text_occlusions <= before_metrics.text_occlusions
            && after.route_length <= before_metrics.route_length * 1.1
        {
            pending.commit();
        }
        Ok(())
    }

    fn fixed_interior_clear(
        &self,
        view: ViewId,
        edge: usize,
        before: &[Point],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let after = self.balance_points(edge);
        if before.len() < 2 || after.len() < 2 {
            return Ok(false);
        }
        let [last_before, last_after] = [before.len() - 1, after.len() - 1];
        let direction = |a: Point, b: Point, c: Point, d: Point| {
            let [x, y, u, v] = [b.x - a.x, b.y - a.y, d.x - c.x, d.y - c.y];
            super::cost::source_add_product(x * u, y, v) > 0.0 && x * v == y * u
        };
        if before[0] != after[0]
            || before[last_before] != after[last_after]
            || !direction(before[0], before[1], after[0], after[1])
            || !direction(
                before[last_before - 1],
                before[last_before],
                after[last_after - 1],
                after[last_after],
            )
        {
            return Ok(false);
        }
        for pair in after.windows(2) {
            let mut unchanged = false;
            for old in before.windows(2) {
                guard.step()?;
                if pair == old {
                    unchanged = true;
                    break;
                }
            }
            if unchanged {
                continue;
            }
            let (a, b) = (pair[0], pair[1]);
            if (a.x != b.x && a.y != b.y) || self.simplify_hits_nodes(view, edge, a, b, guard)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn touches_balance_tree(&self, view: ViewId, edge: usize) -> bool {
        let body = &self.ordered_graph.edges[edge];
        self.node_to_tree(view)
            .is_some_and(|tree| tree.contains_key(&body.from) || tree.contains_key(&body.to))
    }

    fn has_fixed_balancing_ports(&self, edge: usize) -> bool {
        let body = &self.ordered_graph.edges[edge];
        self.edge_columns
            .get(&edge)
            .is_some_and(|columns| columns.iter().any(Option::is_some))
            || self.source_shape_kind(body.from) == D2ShapeKind::Diamond
            || self.source_shape_kind(body.to) == D2ShapeKind::Diamond
    }

    fn balance_points(&self, edge: usize) -> &[Point] {
        self.edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice())
    }
}
