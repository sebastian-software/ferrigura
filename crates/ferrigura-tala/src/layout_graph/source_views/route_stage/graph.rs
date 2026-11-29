// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{graph_stage,route_stage_guard}.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::ovg::MAX_OVG_WORK;
use super::{GraphArena, MAX_ROUTE_STAGE_WORK, SourceRouteGuard, ViewId};
use crate::graph_bounds::fixed_bounding_box;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::layout_graph::source_views::{
    NodeGraphOwnershipJournal, SplitError, SplitOptions, preflight::PreflightError,
};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkErrorKind};
use crate::{Error, Point};

const OVERSHOOT: f64 = 100.0;
pub(super) const MAX_ROUTE_SEARCH_FLAVORS: u64 = 3;
const MAX_ROUTE_SEARCH_WORK: u64 = 120_000_000;
pub(crate) const MAX_EDGE_ROUTING_WORK: u64 =
    MAX_OVG_WORK + MAX_ROUTE_SEARCH_FLAVORS * MAX_ROUTE_SEARCH_WORK + MAX_ROUTE_STAGE_WORK;

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) mod proof;
mod snapshot;
pub(crate) use snapshot::{RoutingSnapshot, VisibilitySnapshot};
mod stage_state;
pub(crate) use stage_state::RouteStageState;

#[derive(Clone, Copy)]
pub(crate) struct SourceGraphRoute {
    pub(crate) force_reroute: bool,
    pub(crate) previously_completed: bool,
}

pub(crate) trait SubgraphObserver<Routed> {
    fn routed(&mut self, arena: &GraphArena, view: ViewId, routes: Routed) -> Result<(), Error>;
}

impl<Routed, F> SubgraphObserver<Routed> for F
where
    F: FnMut(&GraphArena, ViewId, Routed) -> Result<(), Error>,
{
    fn routed(&mut self, arena: &GraphArena, view: ViewId, routes: Routed) -> Result<(), Error> {
        self(arena, view, routes)
    }
}

pub(crate) struct GraphRouteObservers<'a, Routed> {
    pub(crate) subgraph_routed: Option<&'a mut dyn SubgraphObserver<Routed>>,
    pub(crate) routing_completed: Option<&'a mut dyn FnMut()>,
    #[cfg(test)]
    pub(crate) split_owner_changed: Option<&'a mut dyn FnMut(&GraphArena)>,
}

impl<Routed> Default for GraphRouteObservers<'_, Routed> {
    fn default() -> Self {
        Self {
            subgraph_routed: None,
            routing_completed: None,
            #[cfg(test)]
            split_owner_changed: None,
        }
    }
}

impl<Routed> GraphRouteObservers<'_, Routed> {
    fn complete(&mut self) {
        if let Some(observer) = &mut self.routing_completed {
            observer();
        }
    }
}

impl super::super::split::SplitWork for SourceRouteGuard<'_> {
    fn step(&mut self) -> Result<(), SplitError> {
        self.step().map_err(SplitError::Route)
    }

    fn finish(&self) -> Result<(), SplitError> {
        self.finish().map_err(SplitError::Route)
    }
}

impl crate::graph_bounds::BoundsWork for SourceRouteGuard<'_> {
    fn step(&mut self) -> Result<(), WorkError> {
        SourceRouteGuard::step(self).map_err(|error| route_bounds_work_error(error, self.limit()))
    }

    fn finish(&mut self) -> Result<(), WorkError> {
        SourceRouteGuard::finish(self).map_err(|error| route_bounds_work_error(error, self.limit()))
    }
}

fn route_bounds_work_error(error: Error, limit: u64) -> WorkError {
    let kind = match error {
        Error::Cancelled => WorkErrorKind::Cancelled(CancelReason::Cancelled),
        Error::WorkLimit => WorkErrorKind::Limit(i64::try_from(limit).unwrap_or(i64::MAX)),
        _ => unreachable!("source routing bounds only use a live route guard"),
    };
    WorkError {
        location: "EdgeRouting",
        kind,
    }
}

impl GraphArena {
    pub(crate) fn route_source_graph<Router>(
        &mut self,
        view: ViewId,
        options: SourceGraphRoute,
        cancellation: Cancellation<'_>,
        create_router: impl FnOnce(&mut SourceRouteGuard<'_>) -> Result<Router, Error>,
    ) -> Result<bool, Error>
    where
        Router: FnMut(&mut Self, ViewId, &[usize], &mut SourceRouteGuard<'_>) -> Result<(), Error>,
    {
        self.route_source_graph_with_observers(
            view,
            options,
            cancellation,
            MAX_EDGE_ROUTING_WORK,
            create_router,
            GraphRouteObservers::default(),
        )
    }

    /// Routes the graph under one stage budget. Observers run after the
    /// source checkpoints, while a callback failure can still roll back.
    /// Caller-owned observations stay tentative until this call succeeds.
    pub(crate) fn route_source_graph_with_observers<Router, Routed>(
        &mut self,
        view: ViewId,
        options: SourceGraphRoute,
        cancellation: Cancellation<'_>,
        work_limit: u64,
        create_router: impl FnOnce(&mut SourceRouteGuard<'_>) -> Result<Router, Error>,
        observers: GraphRouteObservers<'_, Routed>,
    ) -> Result<bool, Error>
    where
        Router:
            FnMut(&mut Self, ViewId, &[usize], &mut SourceRouteGuard<'_>) -> Result<Routed, Error>,
    {
        let mut guard = SourceRouteGuard::new(cancellation, work_limit)?;
        self.route_source_graph_with_guard(
            view,
            options,
            cancellation,
            &mut guard,
            create_router,
            observers,
        )
    }

    fn route_source_graph_with_guard<Router, Routed>(
        &mut self,
        view: ViewId,
        options: SourceGraphRoute,
        cancellation: Cancellation<'_>,
        guard: &mut SourceRouteGuard<'_>,
        create_router: impl FnOnce(&mut SourceRouteGuard<'_>) -> Result<Router, Error>,
        mut observers: GraphRouteObservers<'_, Routed>,
    ) -> Result<bool, Error>
    where
        Router:
            FnMut(&mut Self, ViewId, &[usize], &mut SourceRouteGuard<'_>) -> Result<Routed, Error>,
    {
        self.validate_source_view(view, cancellation, "EdgeRouting")
            .map_err(PreflightError::into_layout_error)?;
        self.validate_source_route_geometry(view, &[], guard)?;
        let edges = &self.view(view).edges;
        if edges.is_empty() {
            guard.finish()?;
            return Ok(options.previously_completed);
        }
        if options.previously_completed && !options.force_reroute {
            let mut routed = 0;
            for &edge in edges {
                guard.step()?;
                if let Some(points) = self
                    .edge_routes
                    .get(&edge)
                    .filter(|points| !points.is_empty())
                {
                    if points.len() < 2 {
                        return Err(Error::InvalidGraph);
                    }
                    routed += 1;
                }
            }
            if routed == edges.len() {
                observers.complete();
                guard.finish()?;
                return Ok(true);
            }
            if routed != 0 {
                return Err(Error::InvalidGraph);
            }
        }
        self.source_route_transaction(view, &[], guard, |arena, guard| {
            let mut route = create_router(guard)?;
            arena.route_source_components(view, guard, &mut route, &mut observers)?;
            Ok(true)
        })
    }

    fn route_source_components<Routed>(
        &mut self,
        root: ViewId,
        guard: &mut SourceRouteGuard<'_>,
        route: &mut impl FnMut(
            &mut Self,
            ViewId,
            &[usize],
            &mut SourceRouteGuard<'_>,
        ) -> Result<Routed, Error>,
        observers: &mut GraphRouteObservers<'_, Routed>,
    ) -> Result<(), Error> {
        let saved_views = self.views.len();
        let (components, ownership) = self
            .split_subgraphs_tracked(
                root,
                SplitOptions {
                    include_containers: true,
                    include_nears: true,
                    traverse_trees: false,
                },
                guard,
            )
            .map_err(SplitError::into_layout_error)?;
        let result = catch_unwind(AssertUnwindSafe(|| {
            #[cfg(test)]
            if let Some(observe) = &mut observers.split_owner_changed {
                observe(self);
            }
            guard.add(components.len() as u64)?;
            for &component in &components {
                guard.step()?;
                if self.view(component).edges.is_empty() {
                    continue;
                }
                guard.add(self.view(component).nodes.len() as u64)?;
                let [min, max] = self.source_route_stage_bounding_box(component, guard)?;
                let bounds = [
                    Point {
                        x: min.x - OVERSHOOT,
                        y: min.y - OVERSHOOT,
                    },
                    Point {
                        x: max.x + OVERSHOOT,
                        y: max.y + OVERSHOOT,
                    },
                ];
                let nearby =
                    self.nearby_source_route_nodes(&components, component, bounds, guard)?;
                let view = self.view(component);
                guard.add((view.nodes.len() + view.edges.len()) as u64)?;
                self.compute_cell_size(component);
                let output = route(self, component, &nearby, guard)?;
                guard.step()?;
                if let Some(observer) = &mut observers.subgraph_routed {
                    observer.routed(self, component, output)?;
                }
            }
            self.restore_source_route_nodes(root, &components, &ownership, guard)?;
            observers.complete();
            Ok(())
        }));
        ownership.restore(self);
        self.views.truncate(saved_views);
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn source_route_stage_bounding_box(
        &self,
        view: ViewId,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        let view = self.view(view);
        let (mut min, mut max) =
            fixed_bounding_box(&view.nodes, |node| self.bounds_node(node), guard)
                .map_err(|error| error.into_layout_error())?;
        for &edge in &view.edges {
            guard.step()?;
            let len = self.edge_routes.get(&edge).map_or(0, |points| points.len()) as u64;
            guard.add(len)?;
            if len != 0 {
                if self.ordered_graph.edges[edge].label.is_some()
                    && self
                        .edge_labels
                        .get(&edge)
                        .is_some_and(|state| state.anchor.is_some())
                {
                    for _ in 0..2 {
                        guard.add(len)?;
                    }
                }
                if let Some(endpoints) = self.edge_endpoint_labels.get(&edge) {
                    for _ in endpoints.size.iter().flatten() {
                        for _ in 0..3 {
                            guard.add(len)?;
                        }
                    }
                }
            }
            let [start, end] = self.source_route_bounds(edge)?;
            if !start.x.is_infinite() {
                min.x = go_min(min.x, start.x);
                min.y = go_min(min.y, start.y);
                max.x = go_max(max.x, end.x);
                max.y = go_max(max.y, end.y);
            }
        }
        guard.finish()?;
        Ok([
            Point {
                x: min.x.round(),
                y: min.y.round(),
            },
            Point {
                x: max.x.round(),
                y: max.y.round(),
            },
        ])
    }

    fn nearby_source_route_nodes(
        &self,
        components: &[ViewId],
        current: ViewId,
        [min, max]: [Point; 2],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let mut nearby = Vec::new();
        for &component in components {
            guard.step()?;
            if component == current {
                continue;
            }
            for &node in &self.view(component).nodes {
                guard.step()?;
                let point = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
                let body = &self.ordered_graph.nodes[node];
                let right = point.x + body.width;
                let bottom = point.y + body.height;
                if point.x > max.x || point.y > max.y || right < min.x || bottom < min.y {
                    continue;
                }
                let mut overlaps = false;
                for &other in &self.view(current).nodes {
                    guard.step()?;
                    let next = self.node_state[other].top_left.ok_or(Error::InvalidGraph)?;
                    let other = &self.ordered_graph.nodes[other];
                    if point.x < next.x + other.width
                        && next.x < right
                        && point.y < next.y + other.height
                        && next.y < bottom
                    {
                        overlaps = true;
                        break;
                    }
                }
                if !overlaps {
                    nearby.push(node);
                }
            }
        }
        Ok(nearby)
    }

    fn restore_source_route_nodes(
        &mut self,
        root: ViewId,
        components: &[ViewId],
        ownership: &NodeGraphOwnershipJournal,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut seen = HashSet::new();
        let mut pending = Vec::with_capacity(self.view(root).nodes.len());
        let mut enqueue = |node, pending: &mut Vec<_>, guard: &mut SourceRouteGuard<'_>| {
            guard.step()?;
            if seen.insert(node) {
                pending.push(node);
            }
            Ok::<_, Error>(())
        };
        for &component in components {
            for &node in &self.view(component).nodes {
                enqueue(node, &mut pending, guard)?;
            }
        }
        let mut index = 0;
        while let Some(&node) = pending.get(index) {
            index += 1;
            let state = &mut self.node_state[node];
            state.graph = ownership.original_graph(node).unwrap_or(Some(root));
            if state.is_container {
                for &child in self.containers(root).get(&Some(node)).into_iter().flatten() {
                    enqueue(child, &mut pending, guard)?;
                }
            }
            if self.node_state[node].is_cluster_vessel
                && let Some(cluster) = self.clusters(root).get(&node)
            {
                for &child in &self.cluster_records[cluster.0].nodes {
                    enqueue(child, &mut pending, guard)?;
                }
            }
            if let Some(sequence) = self.sequences(root).get(&node) {
                for &child in &self.sequence_records[sequence.0].nodes {
                    enqueue(child, &mut pending, guard)?;
                }
            }
        }
        Ok(())
    }
}
