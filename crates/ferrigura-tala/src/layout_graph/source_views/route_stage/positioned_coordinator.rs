// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go (routeAdditionalEdgesWithResourceLimits).

use super::{
    GraphArena, SourceRouteGuard, ViewId,
    ovg::{OvgBuildLimits, SourceOvgBuild, ports::SourceOvg},
    routing_history::RoutedPath,
};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::{
    Error, Point,
    limits::Cancellation,
    node_shape::D2ShapeKind,
    ovg_seed::flat_search::{Rectangle, trace_d2_shape_border},
};

#[cfg(test)]
mod tests;

impl GraphArena {
    pub(crate) fn route_source_positioned_edges_with_limits(
        &mut self,
        view: ViewId,
        selected: &[usize],
        limits: OvgBuildLimits,
        work_limit: u64,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.route_source_positioned_edges_observed(
            view,
            selected,
            (limits, work_limit),
            cancellation,
            |_| (),
            trace_d2_shape_border,
        )
    }

    fn route_source_positioned_edges_observed(
        &mut self,
        view: ViewId,
        selected: &[usize],
        (limits, work_limit): (OvgBuildLimits, u64),
        cancellation: Cancellation<'_>,
        after_search: impl FnOnce(&Self),
        mut trace_border: impl FnMut(D2ShapeKind, Rectangle, Point, Point) -> Point,
    ) -> Result<(), Error> {
        if cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        if selected.len() > super::super::preflight::REFERENCE_LIMIT {
            return Err(Error::WorkLimit);
        }
        self.validate_source_view(view, cancellation, "RouteEdges")
            .map_err(super::super::preflight::PreflightError::into_layout_error)?;
        if selected.is_empty() {
            return Ok(());
        }
        let graph = self.view(view);
        if graph.nodes.is_empty() || selected.len() > graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        let inventory: FastHashSet<_> = graph.edges.iter().copied().collect();
        let mut selected_set =
            FastHashSet::with_capacity_and_hasher(selected.len(), FastBuildHasher);
        for &edge in selected {
            if !inventory.contains(&edge) || !selected_set.insert(edge) {
                return Err(Error::InvalidGraph);
            }
        }
        for &edge in &graph.edges {
            if !selected_set.contains(&edge) && self.port_path(edge).len() < 2 {
                return Err(Error::InvalidGraph);
            }
        }
        let mut work = SourceRouteGuard::new(cancellation, work_limit)?;
        self.validate_source_route_geometry(view, selected, &mut work)?;
        self.source_route_transaction(view, selected, &mut work, |arena, work| {
            work.add(arena.view(view).nodes.len() as u64)?;
            arena.compute_cell_size(view);
            arena.route_source_additional_edges(
                view,
                selected,
                &selected_set,
                limits,
                cancellation,
            )?;
            after_search(arena);
            work.step()?;
            let edges = arena.view(view).edges.clone();
            for &edge in selected {
                let record = &arena.ordered_graph.edges[edge];
                if record.from == record.to || arena.route_columns(edge).iter().any(Option::is_some)
                {
                    work.step()?;
                } else if let Some(path) =
                    arena.evaluate_straight_fallback(view, edge, &edges, work)?
                {
                    arena.edge_routes.insert(edge, Vec::from(path));
                }
            }
            let mut locked = Vec::with_capacity(edges.len());
            for edge in edges {
                work.step()?;
                if !selected_set.contains(&edge) {
                    locked.push(edge);
                }
            }
            let mut regular = Vec::with_capacity(selected.len());
            for &edge in selected {
                work.step()?;
                if arena.source_positioned_balance_locked(view, edge)? {
                    locked.push(edge);
                } else {
                    regular.push(edge);
                }
            }
            arena.balance_regular_edges(view, &regular, &locked, work)?;
            for &edge in selected {
                arena.trace_source_edge_border_with(edge, work, &mut trace_border)?;
            }
            arena.reorder_source_duplicate_subset(selected, work)?;
            work.step()?;
            arena.source_place_new_edge_labels(view, selected, cancellation)?;
            work.finish()
        })
    }

    fn source_positioned_balance_locked(&self, view: ViewId, edge: usize) -> Result<bool, Error> {
        let record = &self.ordered_graph.edges[edge];
        let endpoints = [record.from, record.to];
        if endpoints.into_iter().any(|node| {
            self.node_to_tree(view)
                .is_some_and(|trees| trees.contains_key(&node))
        }) || record.from == record.to
            || self.route_columns(edge).iter().any(Option::is_some)
            || endpoints
                .into_iter()
                .any(|node| self.source_shape_kind(node) == D2ShapeKind::Diamond)
        {
            return Ok(true);
        }
        let [first, .., last] = self.port_path(edge) else {
            return Err(Error::InvalidGraph);
        };
        Ok((first.x - last.x).abs() == 1.0 || (first.y - last.y).abs() == 1.0)
    }

    pub(super) fn seed_source_selected_loops(
        &mut self,
        selected: &[usize],
        new_edges: &FastHashSet<usize>,
        ovg: &SourceOvg,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(Vec<usize>, Vec<RoutedPath>), Error> {
        let is_loop = |arena: &Self, edge: usize| {
            let edge = &arena.ordered_graph.edges[edge];
            edge.from == edge.to
        };
        if !selected.iter().any(|&edge| is_loop(self, edge)) {
            return Ok((selected.to_vec(), Vec::new()));
        }
        let mut search = Vec::with_capacity(selected.len());
        let mut existing = Vec::new();
        let mut planned = FastHashSet::default();
        let mut routes = FastHashMap::default();
        for &edge in selected {
            work.step(stage)?;
            if !is_loop(self, edge) {
                search.push(edge);
                continue;
            }
            let from = self.ordered_graph.edges[edge].from;
            if planned.insert(from) {
                let incident = &self.ordered_graph.nodes[from].incident_edges;
                for _ in 0..2 {
                    work.reserve_sort(stage, incident.len())?;
                }
                for &peer in incident {
                    let saved_points = if !new_edges.contains(&peer) && is_loop(self, peer) {
                        self.port_path(peer).len() as u64
                    } else {
                        0
                    };
                    work.reserve_work(stage, 1 + saved_points)?;
                }
                for route in self.route_source_selected_loops(from, ovg, new_edges)? {
                    routes.insert(route.edge, route);
                }
            }
            let planned = routes.remove(&edge).ok_or(Error::InvalidGraph)?;
            let mut path = RoutedPath::new(edge, planned.points, planned.vertices)?;
            path.ports = planned.ports;
            existing.push(path);
        }
        Ok((search, existing))
    }
}
