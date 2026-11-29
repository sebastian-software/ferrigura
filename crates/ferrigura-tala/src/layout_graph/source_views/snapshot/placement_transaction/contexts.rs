// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction.go.

use std::collections::HashMap;
use std::sync::Arc;

use super::{
    ExistingOverlaps, GeometryValues, GraphArena, PlacementTransaction,
    PlacementTransactionOptions, PositionedRouteValues, ViewId, WorkGuard, finish, step,
};
use crate::Error;
use crate::layout_graph::source_views::{RoutingCosts, preflight::REFERENCE_LIMIT};

/// A pinned geometry rollback point and the original overlap exceptions.
pub(crate) struct PlacementGeometryContext {
    view: ViewId,
    order: Arc<Vec<usize>>,
    geometry: Arc<GeometryValues>,
    routes: Option<Arc<PositionedRouteValues>>,
    existing: Arc<ExistingOverlaps>,
    options: PlacementTransactionOptions,
}

impl PlacementTransaction {
    pub(crate) fn preserve_geometry_context(&self) -> PlacementGeometryContext {
        PlacementGeometryContext {
            view: self.view,
            order: Arc::clone(&self.order),
            geometry: Arc::clone(&self.geometry),
            routes: self.routes.clone(),
            existing: Arc::clone(&self.existing),
            options: self.options,
        }
    }

    pub(crate) fn clone_geometry_context(
        &self,
        work: &WorkGuard<'_>,
    ) -> Result<PlacementTransaction, Error> {
        self.preserve_geometry_context().transaction(work)
    }
}

impl PlacementGeometryContext {
    pub(crate) fn transaction(&self, work: &WorkGuard<'_>) -> Result<PlacementTransaction, Error> {
        finish(work)?;
        Ok(PlacementTransaction {
            view: self.view,
            order: Arc::clone(&self.order),
            geometry: Arc::clone(&self.geometry),
            routes: self.routes.clone(),
            existing: Arc::clone(&self.existing),
            options: self.options,
            memo: (self.options.affect_containers && self.options.stable_structure)
                .then(super::ContainerMemo::default),
            exceptions: Default::default(),
        })
    }

    pub(crate) fn restore(&self, arena: &mut GraphArena) {
        self.geometry.restore(arena);
        if let Some(routes) = &self.routes {
            routes.restore(arena);
        }
        arena.view_mut(self.view).nodes.clone_from(&self.order);
    }
}

pub(crate) struct PlacementCostRollback {
    view: ViewId,
    before: RoutingCosts,
    captured: Option<(RoutingCosts, HashMap<u64, f64>)>,
}

impl PlacementCostRollback {
    pub(crate) fn new(arena: &GraphArena, view: ViewId) -> Self {
        Self {
            view,
            before: arena.view(view).routing_costs,
            captured: None,
        }
    }

    /// Source only journals the memo once, before the first score could write it.
    pub(crate) fn capture(
        &mut self,
        arena: &GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        if self.captured.is_some() {
            return Ok(());
        }
        let graph = arena.view(self.view);
        let entries = graph.edge_length_cache.len();
        if entries > REFERENCE_LIMIT {
            return Err(Error::WorkLimit);
        }
        for _ in 0..entries {
            step(work)?;
        }
        let saved = (graph.routing_costs, graph.edge_length_cache.clone());
        finish(work)?;
        self.captured = Some(saved);
        Ok(())
    }

    pub(crate) fn restore(self, arena: &mut GraphArena) {
        let graph = arena.view_mut(self.view);
        if let Some((routing_costs, memo)) = self.captured {
            graph.routing_costs = routing_costs;
            graph.edge_length_cache = memo;
        } else {
            graph.routing_costs = self.before;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::Point;
    use crate::layout_graph::source_views::{PlacementCandidate, tests::arena};
    use crate::limits::Cancellation;

    #[test]
    fn nested_geometry_update_detaches_from_both_original_rollback_handles() {
        let mut arena = arena(1, &[]);
        let view = arena.root();
        let before = arena.node_state[0].top_left;
        let polls = Cell::new(0);
        let reason = || {
            polls.set(polls.get() + 1);
            None
        };
        let cancellation = Cancellation::Poll(&reason);
        let mut work = WorkGuard::new(cancellation, "NestedGeometry", 1000).unwrap();
        let txn = arena
            .begin_placement_transaction(view, PlacementTransactionOptions::default(), &mut work)
            .unwrap();
        let root = txn.preserve_geometry_context();
        let prior = (work.used(), polls.get());
        let mut nested = txn.clone_geometry_context(&work).unwrap();
        assert_eq!((work.used(), polls.get()), (prior.0, prior.1 + 1));
        let changed = Some(Point {
            x: 123.25,
            y: -21.25,
        });
        nested
            .commit(&mut arena, cancellation, &mut work, |arena, _| {
                arena.node_state[0].top_left = changed;
                Ok(PlacementCandidate::Accepted)
            })
            .unwrap();
        nested.update_state(&mut arena, &mut work).unwrap();
        txn.rollback(&mut arena);
        assert_eq!(arena.node_state[0].top_left, before);
        nested.rollback(&mut arena);
        assert_eq!(arena.node_state[0].top_left, changed);
        root.restore(&mut arena);
        assert_eq!(arena.node_state[0].top_left, before);
    }

    #[test]
    fn placement_cost_journal_charges_once_and_retains_uncaptured_memo() {
        let mut arena = arena(0, &[]);
        let view = arena.root();
        arena
            .view_mut(view)
            .edge_length_cache
            .extend([(3, 8.0), (6, 9.0)]);
        arena.view_mut(view).routing_costs.turn = 22.0;
        let mut work = WorkGuard::new(Cancellation::None, "CostJournal", 100).unwrap();
        let mut journal = PlacementCostRollback::new(&arena, view);
        journal.capture(&arena, &mut work).unwrap();
        arena.view_mut(view).edge_length_cache.insert(15, 22.0);
        arena.view_mut(view).routing_costs.turn = 19.0;
        journal.capture(&arena, &mut work).unwrap();
        assert_eq!(work.used(), 2);
        journal.restore(&mut arena);
        assert_eq!(arena.view(view).routing_costs.turn, 22.0);
        assert_eq!(
            arena.view(view).edge_length_cache,
            HashMap::from([(3, 8.0), (6, 9.0)])
        );

        let mut limited = WorkGuard::new(Cancellation::None, "CostJournal", 1).unwrap();
        let mut journal = PlacementCostRollback::new(&arena, view);
        assert_eq!(journal.capture(&arena, &mut limited), Err(Error::WorkLimit));
        arena.view_mut(view).routing_costs.turn = 12.0;
        arena.view_mut(view).edge_length_cache.insert(17, 15.0);
        journal.restore(&mut arena);
        assert_eq!(arena.view(view).routing_costs.turn, 22.0);
        assert_eq!(arena.view(view).edge_length_cache.get(&17), Some(&15.0));
    }
}
