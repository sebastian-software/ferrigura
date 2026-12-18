// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,existing_overlaps}.go.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::thread::LocalKey;

use super::geometry::{GeometryValues, PositionedRouteValues};
use crate::Error;
use crate::geometry::Box;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::layout_graph::{
    geometry::{boxes_overlap, finite_positioned_box, go_max},
    scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease},
};
use crate::limits::{WorkError, WorkGuard};

mod commit;
mod containers;
mod contexts;
pub(crate) use contexts::{PlacementCostRollback, PlacementGeometryContext};
mod memo;
mod operations;
pub(crate) use operations::PlacementOperations;
mod prefilter;
mod storage;
pub(crate) use storage::TransactionStorage;
use storage::{PlacementFrame, ReusableState};
#[cfg(test)]
mod resource_tests;
#[cfg(test)]
mod semantics_tests;
pub(crate) use commit::{CandidateRejection, PlacementCandidate, PlacementOperationError};
use memo::ContainerMemo;
#[cfg(any(test, feature = "oracle-probes"))]
pub use memo::proof::{StableTransactionScenario, stable_transaction_checkpoints};
#[cfg(test)]
pub(in crate::layout_graph::source_views) use semantics_tests::prefilter_history::prefilter_graph;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{PlacementTransactionScenario, placement_transaction_checkpoint};

const MAX_OVERLAP_REFERENCES: usize = 4_000_000;

#[derive(Clone, Copy, Default)]
pub(crate) struct PlacementTransactionOptions {
    pub(crate) ignore_container_escape: bool,
    pub(crate) affect_containers: bool,
    pub(crate) stable_structure: bool,
}

pub(crate) struct PlacementTransaction {
    view: ViewId,
    geometry: Arc<ReusableState<PlacementFrame>>,
    spare_geometry: Option<ReusableState<PlacementFrame>>,
    routes: Option<Arc<PositionedRouteValues>>,
    existing: Arc<ReusableState<ExistingOverlaps>>,
    options: PlacementTransactionOptions,
    memo: Option<ContainerMemo>,
    exceptions: ExceptionIndex,
}

// The positional index is independent of the rollback point's node order.
#[derive(Default)]
struct ExceptionIndex {
    order: Vec<usize>,
    ready: bool,
}

impl GraphArena {
    /// Starts the source no-route placement transaction using an already
    /// acquired, caller-owned work guard.
    pub(crate) fn begin_placement_transaction(
        &self,
        view: ViewId,
        options: PlacementTransactionOptions,
        work: &mut WorkGuard<'_>,
    ) -> Result<PlacementTransaction, Error> {
        self.begin_placement_transaction_with_routes(view, options, false, work)
    }

    pub(crate) fn begin_placement_transaction_with_routes(
        &self,
        view: ViewId,
        options: PlacementTransactionOptions,
        record_routes: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<PlacementTransaction, Error> {
        // The request guard retrieval checks cancellation before construction.
        finish(work)?;
        self.begin_placement_transaction_with_geometry(view, options, record_routes, work)
    }

    pub(crate) fn begin_placement_transaction_with_guard(
        &self,
        view: ViewId,
        options: PlacementTransactionOptions,
        work: &mut WorkGuard<'_>,
    ) -> Result<PlacementTransaction, Error> {
        self.begin_placement_transaction_with_geometry(view, options, false, work)
    }

    fn begin_placement_transaction_with_geometry(
        &self,
        view: ViewId,
        options: PlacementTransactionOptions,
        record_routes: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<PlacementTransaction, Error> {
        finish(work)?;
        let storage = &self.view(view).placement_storage;
        let mut geometry = storage.take::<PlacementFrame>();
        let routes = capture_placement(self, view, record_routes, &mut geometry, work)?;
        let mut existing = storage.take::<ExistingOverlaps>();
        existing.refresh(self, view, work, MAX_OVERLAP_REFERENCES)?;
        finish(work)?;
        Ok(PlacementTransaction {
            view,
            geometry: Arc::new(geometry),
            spare_geometry: None,
            routes,
            existing: Arc::new(existing),
            options,
            memo: (options.affect_containers && options.stable_structure)
                .then(ContainerMemo::default),
            exceptions: ExceptionIndex::default(),
        })
    }
}

fn capture_placement(
    arena: &GraphArena,
    view: ViewId,
    record_routes: bool,
    frame: &mut PlacementFrame,
    work: &mut WorkGuard<'_>,
) -> Result<Option<Arc<PositionedRouteValues>>, Error> {
    let mut capture = || -> Result<_, super::SnapshotError> {
        let nodes = arena.snapshot_geometry_prefix(view, work)?;
        let routes = if record_routes {
            Some(Arc::new(GeometryValues::capture_route_values(
                arena, view, &nodes, work,
            )?))
        } else {
            None
        };
        frame.geometry.refresh(arena, view, nodes, work)?;
        frame.order.clone_from(&arena.view(view).nodes);
        Ok(routes)
    };
    capture().map_err(super::SnapshotError::into_layout_error)
}

impl PlacementTransaction {
    /// Replaces the rollback coordinates after an accepted trial. Its
    /// overlap exemptions remain anchored to transaction construction.
    pub(crate) fn update_state(
        &mut self,
        arena: &mut GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut geometry = self.spare_geometry.take().unwrap_or_else(|| {
            arena
                .view(self.view)
                .placement_storage
                .take::<PlacementFrame>()
        });
        match capture_placement(arena, self.view, self.routes.is_some(), &mut geometry, work) {
            Ok(routes) => {
                self.routes = routes;
                let previous = std::mem::replace(&mut self.geometry, Arc::new(geometry));
                self.spare_geometry = Arc::try_unwrap(previous).ok();
                Ok(())
            }
            Err(error) => {
                self.spare_geometry = Some(geometry);
                self.rollback(arena);
                Err(error)
            }
        }
    }

    pub(crate) fn rollback(&self, arena: &mut GraphArena) {
        self.geometry.restore(arena);
        if let Some(routes) = &self.routes {
            routes.restore(arena);
        }
        arena
            .view_mut(self.view)
            .nodes
            .clone_from(&self.geometry.order);
    }
}

#[derive(Default)]
pub(in crate::layout_graph::source_views) struct ExistingOverlaps {
    nodes: Vec<usize>,
    index: crate::fast_hash::FastHashMap<usize, usize>,
    near: Vec<Vec<usize>>,
    exact: Vec<Vec<usize>>,
}

impl ExistingOverlaps {
    pub(in crate::layout_graph::source_views) fn from_near_map(
        pairs: &HashMap<usize, HashSet<usize>>,
    ) -> Option<Self> {
        if pairs.is_empty() {
            return None;
        }
        let mut result = Self::default();
        for (&node, others) in pairs {
            let row = result.intern(node);
            for &other in others {
                let index = result.intern(other);
                result.near[row].push(index);
            }
        }
        Some(result)
    }

    #[cfg(test)]
    fn capture(
        arena: &GraphArena,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        reference_limit: usize,
    ) -> Result<Self, Error> {
        let mut overlaps = Self::default();
        overlaps.refresh(arena, view, work, reference_limit)?;
        Ok(overlaps)
    }

    fn refresh(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        reference_limit: usize,
    ) -> Result<(), Error> {
        let padding = sweep_padding(arena, view, work)?;
        let mut placed = Vec::new();
        for (position, &node) in arena.view(view).nodes.iter().enumerate() {
            step(work)?;
            if let Some(area) = arena.node_box(node)?.filter(|_| finite(arena, node)) {
                placed.push((node, position, area));
            }
        }
        step(work)?;
        let mut visited =
            HashSet::with_capacity_and_hasher(placed.len(), crate::fast_hash::FastBuildHasher);
        let deduplicate = placed.iter().any(|&(node, _, _)| !visited.insert(node));
        placed.sort_by(|&(a, i, first), &(b, j, second)| {
            first
                .x
                .partial_cmp(&second.x)
                .expect("finite positioned boxes")
                .then_with(|| {
                    arena.ordered_graph.nodes[a]
                        .id
                        .cmp(&arena.ordered_graph.nodes[b].id)
                })
                .then_with(|| i.cmp(&j))
        });
        let mut retained = 0;
        let mut active = Vec::new();
        for (current, _, area) in placed {
            step(work)?;
            let mut kept = 0;
            for cursor in 0..active.len() {
                step(work)?;
                let (other, bounds): (usize, Box) = active[cursor];
                if other == current || bounds.right() + padding <= area.x {
                    continue;
                }
                active[kept] = (other, bounds);
                kept += 1;
                if bounds.y >= area.bottom() + padding || area.y >= bounds.bottom() + padding {
                    continue;
                }
                if boxes_overlap(area, bounds, 0.0) {
                    self.add_pair(
                        current,
                        other,
                        true,
                        deduplicate,
                        &mut retained,
                        reference_limit,
                    )?;
                }
                if arena.nodes_overlap(current, other)? || arena.nodes_overlap(other, current)? {
                    self.add_pair(
                        current,
                        other,
                        false,
                        deduplicate,
                        &mut retained,
                        reference_limit,
                    )?;
                }
            }
            active.truncate(kept);
            active.push((current, area));
        }
        finish(work)?;
        Ok(())
    }

    fn add_pair(
        &mut self,
        first: usize,
        second: usize,
        exact: bool,
        deduplicate: bool,
        retained: &mut usize,
        reference_limit: usize,
    ) -> Result<(), Error> {
        if reference_limit
            .checked_sub(2)
            .is_none_or(|room| *retained > room)
        {
            return Err(Error::WorkLimit);
        }
        let first = self.intern(first);
        let second = self.intern(second);
        let rows = if exact {
            &mut self.exact
        } else {
            &mut self.near
        };
        if !deduplicate || !rows[first].contains(&second) {
            rows[first].push(second);
            rows[second].push(first);
        }
        *retained += 2;
        Ok(())
    }

    fn intern(&mut self, node: usize) -> usize {
        *self.index.entry(node).or_insert_with(|| {
            let position = self.nodes.len();
            self.nodes.push(node);
            if position == self.near.len() {
                self.near.push(Vec::new());
                self.exact.push(Vec::new());
            }
            position
        })
    }

    pub(in crate::layout_graph::source_views) fn contains(
        &self,
        first: usize,
        second: usize,
        exact: bool,
    ) -> bool {
        let Some((&first, &second)) = self.index.get(&first).zip(self.index.get(&second)) else {
            return false;
        };
        let rows = if exact { &self.exact } else { &self.near };
        rows[first].contains(&second)
    }
}

#[derive(Default)]
struct TransactionEdgeSet {
    edges: HashSet<usize>,
}

thread_local! {
    static SWEEP_EDGE_SET: Cell<Option<TransactionEdgeSet>> = const { Cell::new(None) };
}

impl Scratch for TransactionEdgeSet {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &SWEEP_EDGE_SET
    }

    fn reset_for_pool(&mut self) -> bool {
        if self.edges.capacity() > MAX_RETAINED_ENTRIES {
            return false;
        }
        self.edges.clear();
        true
    }
}

fn sweep_padding(arena: &GraphArena, view: ViewId, work: &mut WorkGuard<'_>) -> Result<f64, Error> {
    let mut margin = 0.0;
    let mut loops = 0.0;
    let mut edge_padding = 120.0;
    let mut scratch = ScratchLease::<TransactionEdgeSet>::new();
    let edges = &mut scratch.edges;
    let mut units = 0;
    let result = (|| {
        for &node in &arena.view(view).nodes {
            units += 1;
            let body = &arena.node_state[node];
            if body.top_left.is_some() && !finite(arena, node) {
                if body.is_container
                    && arena
                        .containers(view)
                        .get(&Some(node))
                        .is_none_or(Vec::is_empty)
                {
                    continue;
                }
                return Err(Error::InvalidGraph);
            }
            for value in body.margin {
                if !value.is_finite() {
                    return Err(Error::InvalidGraph);
                }
                margin = go_max(margin, value);
            }
            if let Some(offsets) = body.loop_offset_values() {
                for value in offsets.into_iter().flatten() {
                    units += 1;
                    if !value.is_finite() {
                        return Err(Error::InvalidGraph);
                    }
                    loops = go_max(loops, value);
                }
            }
            for &edge in &arena.ordered_graph.nodes[node].incident_edges {
                units += 1;
                let body = arena
                    .ordered_graph
                    .edges
                    .get(edge)
                    .ok_or(Error::InvalidGraph)?;
                edge_padding = go_max(edge_padding, go_max(body.min_width, body.min_height));
                edges.insert(edge);
            }
        }
        for &edge in &arena.view(view).edges {
            units += 1;
            let body = arena
                .ordered_graph
                .edges
                .get(edge)
                .ok_or(Error::InvalidGraph)?;
            edge_padding = go_max(edge_padding, go_max(body.min_width, body.min_height));
            edges.insert(edge);
        }
        units += edges.len() as i64;
        Ok(())
    })();
    charge(work, units)?;
    result?;
    let padding = go_max(edge_padding, go_max(2.0 * margin, 20.0 + 2.0 * loops));
    if !padding.is_finite() {
        return Err(Error::InvalidGraph);
    }
    finish(work)?;
    Ok(padding)
}

fn finite(arena: &GraphArena, node: usize) -> bool {
    let body = &arena.ordered_graph.nodes[node];
    finite_positioned_box(arena.node_state[node].top_left, body.width, body.height)
}

fn charge(work: &mut WorkGuard<'_>, units: i64) -> Result<(), Error> {
    if units == 0 {
        return Ok(());
    }
    work.add(units).map_err(WorkError::into_layout_error)
}

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

fn finish(work: &WorkGuard<'_>) -> Result<(), Error> {
    work.finish().map_err(WorkError::into_layout_error)
}

#[cfg(test)]
mod release_tests;
