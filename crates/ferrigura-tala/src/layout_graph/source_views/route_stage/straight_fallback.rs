// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,standalone_route_guard}.go.

use super::super::{RoutingCosts, edge_routes::EdgeRoute};
use super::{
    Error, GraphArena, SourceRouteGuard, SourceRouteWork, ViewId, cost::route_distance,
    straight_line::NON_ORTHOGONAL_FACTOR,
};
use crate::fast_hash::FastHashSet;
use crate::{Point, limits::Cancellation};

#[cfg(test)]
mod tests;

pub(super) const STAGE: &str = "EdgeRouting";
const LOWER_JITTER_THRESHOLD: f64 = 5.0;

impl GraphArena {
    pub(crate) fn straight_source_edges_fallback(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut guard = SourceRouteGuard::unbounded(cancellation)?;
        self.straight_source_fallback_with_guard(view, &mut guard)
    }

    pub(super) fn straight_source_fallback_with_guard(
        &mut self,
        view: ViewId,
        work: &mut impl SourceRouteWork,
    ) -> Result<(), Error> {
        let mut grouped = FastHashSet::default();
        for &cluster in self.clusters(view).values() {
            work.step()?;
            for &member in &self.cluster_records[cluster.0].nodes {
                work.step()?;
                grouped.insert(member);
            }
        }
        let trees =
            self.source_add_isolated_tree_edges(view, self.source_internal_tree_edges(view)?)?;
        let first = {
            let edges = &self.view(view).edges;
            let mut first = None;
            for (index, &edge) in edges.iter().enumerate() {
                work.step()?;
                if self.straight_fallback_candidate(edge, &grouped, &trees) {
                    first = Some(index);
                    break;
                }
            }
            first
        };
        let Some(first) = first else {
            return Ok(());
        };
        let all_edges = self.view(view).edges.clone();
        let mut pending = FallbackChanges::new(self, view);
        for (offset, &edge) in all_edges[first..].iter().enumerate() {
            if offset != 0 {
                work.step()?;
                if !pending
                    .arena
                    .straight_fallback_candidate(edge, &grouped, &trees)
                {
                    continue;
                }
            }
            if let Some(route) = pending
                .arena
                .evaluate_straight_fallback(view, edge, &all_edges, work)?
            {
                pending.replace(edge, route);
            }
        }
        work.check()?;
        pending.committed = true;
        Ok(())
    }

    fn straight_fallback_candidate(
        &self,
        edge: usize,
        grouped: &FastHashSet<usize>,
        trees: &FastHashSet<usize>,
    ) -> bool {
        let record = &self.ordered_graph.edges[edge];
        !grouped.contains(&record.from)
            && !grouped.contains(&record.to)
            && !trees.contains(&edge)
            && self.node_state[record.from].hierarchy.is_none()
            && self.route_columns(edge).iter().all(Option::is_none)
    }

    pub(super) fn evaluate_straight_fallback(
        &mut self,
        view: ViewId,
        edge: usize,
        edges: &[usize],
        work: &mut impl SourceRouteWork,
    ) -> Result<Option<[Point; 2]>, Error> {
        work.step()?;
        let existing =
            self.source_estimate_route_cost(self.port_path(edge), Some(edge), edges, work)?;
        let Some(line) = self.source_route_line(view, edge, edges, None, work)? else {
            return Ok(None);
        };
        let route = self.port_path(edge);
        let mut cost = line.cost;
        if let [_, second, third, _] = route
            && route_distance(*second, *third) <= LOWER_JITTER_THRESHOLD
        {
            cost /= NON_ORTHOGONAL_FACTOR;
        }
        work.step()?;
        Ok((cost < existing).then_some(line.points))
    }
}

struct FallbackChanges<'a> {
    arena: &'a mut GraphArena,
    view: ViewId,
    costs_before: RoutingCosts,
    routes_before: Vec<(usize, Option<EdgeRoute>)>,
    committed: bool,
}

impl<'a> FallbackChanges<'a> {
    fn new(arena: &'a mut GraphArena, view: ViewId) -> Self {
        Self {
            costs_before: arena.view(view).routing_costs(),
            arena,
            view,
            routes_before: Vec::new(),
            committed: false,
        }
    }

    fn replace(&mut self, edge: usize, points: [Point; 2]) {
        let previous = self.arena.edge_routes.insert(edge, Vec::from(points));
        self.routes_before.push((edge, previous));
    }
}

impl Drop for FallbackChanges<'_> {
    fn drop(&mut self) {
        if !self.committed {
            for (edge, points) in self.routes_before.drain(..).rev() {
                if let Some(points) = points {
                    self.arena.edge_routes.insert(edge, points);
                } else {
                    self.arena.edge_routes.remove(&edge);
                }
            }
            *self.arena.view_mut(self.view).routing_costs_mut() = self.costs_before;
        }
    }
}
