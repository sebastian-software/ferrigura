// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{route_stage_guard,work}.go.

use super::{GraphArena, ViewId};
use crate::Error;
use crate::fast_hash::FastHashSet;
use crate::limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS};

mod balance_segments;
mod cluster_branching;
mod cost;
mod crosshatch;
pub(crate) mod graph;
#[cfg(any(test, feature = "oracle-probes"))]
pub use graph::proof::{SourceGraphRoutingScenario, source_graph_routing_checkpoints};
mod mutation;
mod nudge;
mod ovg;
pub(crate) use ovg::OvgBuildLimits;
mod point_capacity;
mod positioned_coordinator;
#[cfg(test)]
mod post_route_tests;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
mod refine_selected;
mod reorder_duplicates;
pub(crate) mod route_component;
pub(crate) mod route_loops;
pub(crate) mod route_search_work;
pub(crate) mod route_slingshot;
mod routing_history;
pub(crate) mod selected_routes;
#[cfg(any(test, feature = "oracle-probes"))]
pub use route_slingshot::proof::{SourceSlingshotScenario, source_slingshot_checkpoints};
pub(crate) mod route_caption_cost;
pub(crate) mod route_flavors;
#[cfg(any(test, feature = "oracle-probes"))]
pub use route_caption_cost::proof::{SourceRouteCaptionScenario, source_route_caption_checkpoints};
mod shortcut;
mod simplify;
mod sorting;
pub(crate) use sorting::stable_sort as stable_source_route_sort;
mod straight_fallback;
mod straight_line;
mod swap_ports;
mod trace_border;
pub(crate) mod tree_lane;
pub(crate) mod tunnels;
pub(crate) mod weighted;
#[cfg(any(test, feature = "oracle-probes"))]
pub use ovg::hierarchy::proof::{
    SourceRoutingHierarchyScenario, source_routing_hierarchy_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use ovg::ports::proof::{SourceOvgPortsScenario, source_ovg_ports_checkpoints};
pub(crate) use point_capacity::{go_grow_route_points, go_single_push_route_capacity};
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{
    SourceRouteStageScenario, source_balance_checkpoints, source_cluster_branching_checkpoints,
    source_crosshatch_checkpoints, source_reorder_duplicates_checkpoints,
    source_shortcut_checkpoints, source_simplify_checkpoints, source_straight_fallback_checkpoints,
    source_swap_checkpoints, source_trace_border_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use tunnels::proof::{SourceTunnelScenario, source_tunnel_checkpoints};

pub(crate) const MAX_ROUTE_STAGE_WORK: u64 = 50_000_000;
const CONTEXT_STRIDE: u64 = 1024;

/// The source's independent unsigned budget for one routing stage.
pub(crate) struct SourceRouteGuard<'a> {
    cancellation: Cancellation<'a>,
    used: u64,
    limit: u64,
    poll_always: bool,
    limit_refused: bool,
    #[cfg(test)]
    route_write: Option<&'a dyn Fn(usize)>,
}

impl<'a> SourceRouteGuard<'a> {
    pub(crate) fn new(cancellation: Cancellation<'a>, limit: u64) -> Result<Self, Error> {
        let guard = Self {
            cancellation,
            used: 0,
            limit,
            poll_always: false,
            limit_refused: false,
            #[cfg(test)]
            route_write: None,
        };
        guard.finish()?;
        Ok(guard)
    }

    /// Source stages without a separate allowance poll after every charge.
    pub(crate) fn unbounded(cancellation: Cancellation<'a>) -> Result<Self, Error> {
        let mut guard = Self::new(cancellation, u64::MAX)?;
        guard.poll_always = true;
        Ok(guard)
    }

    pub(crate) fn step(&mut self) -> Result<(), Error> {
        self.add(1)
    }

    pub(crate) fn add(&mut self, units: u64) -> Result<(), Error> {
        let previous = self.used;
        if units > self.limit - previous {
            self.finish()?;
            self.limit_refused = true;
            return Err(Error::WorkLimit);
        }
        self.used += units;
        if self.poll_always || units == 0 || previous / CONTEXT_STRIDE != self.used / CONTEXT_STRIDE
        {
            self.finish()?;
        }
        Ok(())
    }

    pub(crate) fn finish(&self) -> Result<(), Error> {
        if self.cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    fn limit_refused(&self) -> bool {
        self.limit_refused
    }

    pub(crate) fn limit(&self) -> u64 {
        self.limit
    }

    #[cfg(test)]
    fn notify_route_write(&self, edge: usize) {
        if let Some(observe) = self.route_write {
            observe(edge);
        }
    }
}

/// Source route algorithms accept either a local stage guard or the
/// coordinator's search/aggregate guard.
pub(crate) trait SourceRouteWork {
    fn add(&mut self, units: u64) -> Result<(), Error>;
    fn check(&self) -> Result<(), Error>;

    fn step(&mut self) -> Result<(), Error> {
        self.add(1)
    }
}

impl SourceRouteWork for SourceRouteGuard<'_> {
    fn add(&mut self, units: u64) -> Result<(), Error> {
        Self::add(self, units)
    }

    fn check(&self) -> Result<(), Error> {
        self.finish()
    }
}

impl GraphArena {
    pub(crate) fn run_source_route_stage<T>(
        &mut self,
        view: ViewId,
        extra: &[usize],
        location: &'static str,
        cancellation: Cancellation<'_>,
        stage: impl FnOnce(&mut Self, &mut SourceRouteGuard<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.run_source_route_stage_with_limit(
            view,
            extra,
            location,
            MAX_ROUTE_STAGE_WORK,
            cancellation,
            stage,
        )
    }

    pub(super) fn run_source_route_stage_with_limit<'a, T>(
        &mut self,
        view: ViewId,
        extra: &[usize],
        location: &'static str,
        limit: u64,
        cancellation: Cancellation<'a>,
        stage: impl FnOnce(&mut Self, &mut SourceRouteGuard<'a>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.validate_source_view(view, cancellation, location)
            .map_err(super::preflight::PreflightError::into_layout_error)?;
        let mut guard = SourceRouteGuard::new(cancellation, limit)?;
        self.validate_source_route_geometry(view, extra, &mut guard)?;
        self.source_route_transaction(view, extra, &mut guard, stage)
    }

    /// Captures the route-stage mutation state after source topology and
    /// geometry preflight. The same budget remains active during the callback.
    pub(crate) fn source_route_transaction<'a, T>(
        &mut self,
        view: ViewId,
        extra: &[usize],
        guard: &mut SourceRouteGuard<'a>,
        stage: impl FnOnce(&mut Self, &mut SourceRouteGuard<'a>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let snapshot = mutation::RouteMutations::capture(self, view, extra, guard)?;
        let mut pending = mutation::PendingRouteStage::new(self, snapshot);
        let value = stage(pending.arena(), guard)?;
        guard.finish()?;
        pending.commit();
        Ok(value)
    }

    pub(crate) fn validate_source_route_geometry(
        &self,
        view: ViewId,
        extra: &[usize],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        if extra.len() > super::preflight::REFERENCE_LIMIT {
            return Err(Error::WorkLimit);
        }
        let view = self.view(view);
        let mut nodes = FastHashSet::default();
        for &node in &view.nodes {
            validate_node(self, node, &mut nodes, guard)?;
        }
        let graph_nodes = nodes.clone();
        let mut seen = FastHashSet::default();
        let mut route_capacity = 0_usize;
        let mut visit = |edge: usize, require_graph_endpoints: bool| {
            guard.step()?;
            if !seen.insert(edge) {
                return Ok(());
            }
            let edge_body = self
                .ordered_graph
                .edges
                .get(edge)
                .ok_or(Error::InvalidGraph)?;
            if require_graph_endpoints
                && !(graph_nodes.contains(&edge_body.from) && graph_nodes.contains(&edge_body.to))
            {
                return Err(Error::InvalidGraph);
            }
            let points = self.edge_routes.get(&edge);
            let capacity = points.map_or(0, |points| points.capacity());
            route_capacity = route_capacity
                .checked_add(capacity)
                .filter(|&total| total <= MAX_POSITIONED_ROUTE_POINTS)
                .ok_or(Error::WorkLimit)?;
            if points.is_some_and(|points| points.len() == 1) {
                return Err(Error::InvalidGraph);
            }
            if self.graph_json_metadata.has_non_edge_label_position(edge) {
                return Err(Error::InvalidGraph);
            }
            validate_node(self, edge_body.from, &mut nodes, guard)?;
            validate_node(self, edge_body.to, &mut nodes, guard)?;
            if let Some(points) = points {
                for point in points {
                    guard.step()?;
                    if !(point.x.is_finite() && point.y.is_finite()) {
                        return Err(Error::InvalidGraph);
                    }
                }
            }
            Ok(())
        };
        for &edge in &view.edges {
            visit(edge, true)?;
        }
        for &node in &view.nodes {
            for &edge in &self.ordered_graph.nodes[node].incident_edges {
                visit(edge, false)?;
            }
        }
        for &edge in extra {
            visit(edge, false)?;
        }
        guard.finish()
    }

    pub(crate) fn is_source_route_descendant(
        &self,
        descendant: usize,
        ancestor: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        self.is_source_route_descendant_with(descendant, ancestor, || guard.step())
    }

    fn is_source_route_descendant_with(
        &self,
        descendant: usize,
        ancestor: usize,
        mut step: impl FnMut() -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let mut current = Some(descendant);
        loop {
            step()?;
            let Some(node) = current else {
                return Ok(false);
            };
            if node == ancestor {
                return Ok(true);
            }
            let state = &self.node_state[node];
            if let Some(parent) = self.ordered_graph.nodes[node].parent {
                current = Some(parent);
            } else if let Some(cluster) = state.cluster {
                current = self.cluster_records[cluster.0].vessel;
            } else if let Some(sequence) = state.sequence {
                current = self.sequence_records[sequence.0].vessel;
            } else {
                return Ok(false);
            }
        }
    }
}

fn validate_node(
    arena: &GraphArena,
    slot: usize,
    seen: &mut FastHashSet<usize>,
    guard: &mut SourceRouteGuard<'_>,
) -> Result<(), Error> {
    guard.step()?;
    if seen.insert(slot)
        && arena
            .node_state
            .get(slot)
            .and_then(|node| node.top_left)
            .is_none()
    {
        return Err(Error::InvalidGraph);
    }
    Ok(())
}
