// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{stages,gapreduction,gap_noop_replay}.go.

use std::cmp::Reverse;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{
    Cancellation, CompactionAxis, Error, GapDirection, GapReduction, GraphArena,
    PlacementCandidate, PlacementCostRollback, PlacementTransaction, PlacementTransactionOptions,
    Reduction, ViewId, WorkError, WorkGuard,
};
use crate::layout_graph::source_views::snapshot::GapGeometryImage;

#[cfg(test)]
mod tests;

#[cfg(test)]
const STAGE: &str = "GapNormalizationTransactions";
#[cfg(test)]
const MAX_TRANSACTION_WORK: i64 = 1_000_000_000;

impl GraphArena {
    #[cfg(test)]
    pub(crate) fn normalize_source_gaps(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK)
            .map_err(WorkError::into_layout_error)?;
        self.normalize_source_gaps_with_guard(view, cancellation, &mut work, true)
    }

    pub(crate) fn normalize_source_gaps_in_request(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        self.normalize_source_gaps_with_guard(view, cancellation, work, true)
    }

    pub(super) fn normalize_source_gaps_with_guard(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        replay_noops: bool,
    ) -> Result<bool, Error> {
        let mut transaction = self.begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..PlacementTransactionOptions::default()
            },
            work,
        )?;
        let original = transaction.preserve_geometry_context();
        let cell_size = self.view(view).cell_size;
        let mut costs = PlacementCostRollback::new(self, view);
        let mut stage = GapStage {
            view,
            transaction: &mut transaction,
            costs: &mut costs,
            noops: NoopReplay::new(replay_noops),
            cancellation,
        };
        let result = catch_unwind(AssertUnwindSafe(|| stage.run(self, work)));
        if !matches!(&result, Ok(Ok(_))) {
            original.restore(self);
            self.view_mut(view).cell_size = cell_size;
            costs.restore(self);
        }
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }
}

struct GapStage<'a, 'c> {
    view: ViewId,
    transaction: &'a mut PlacementTransaction,
    costs: &'a mut PlacementCostRollback,
    noops: NoopReplay,
    cancellation: Cancellation<'c>,
}

impl GapStage<'_, '_> {
    fn run(&mut self, arena: &mut GraphArena, work: &mut WorkGuard<'_>) -> Result<bool, Error> {
        let containers = arena
            .container_rdfs_order(self.view, None, || work.step())
            .map_err(WorkError::into_layout_error)?;
        let mut changed = false;
        for container in containers {
            let descendants = arena.all_descendants(self.view, Some(container), false);
            changed |= self.passes(arena, &descendants, work)?;
        }
        for axis in [CompactionAxis::Horizontal, CompactionAxis::Vertical] {
            let nodes = arena.view(self.view).nodes.clone();
            changed |= self.direction_pair(arena, &nodes, axis, work)?;
        }
        arena.view_mut(self.view).routing_costs_mut().turn = 0.0;
        arena.sync_source_sequences(self.view)?;
        arena.sync_source_clusters(self.view)?;
        finish(work)?;
        Ok(changed)
    }

    fn passes(
        &mut self,
        arena: &mut GraphArena,
        nodes: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut changed = false;
        for axis in [CompactionAxis::Horizontal, CompactionAxis::Vertical] {
            changed |= self.direction_pair(arena, nodes, axis, work)?;
        }
        Ok(changed)
    }

    fn direction_pair(
        &mut self,
        arena: &mut GraphArena,
        nodes: &[usize],
        axis: CompactionAxis,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut changed = false;
        for direction in [GapDirection::Forward, GapDirection::Backward] {
            changed |= self.pass(
                arena,
                nodes,
                GapReduction {
                    axis,
                    direction,
                    recover_symmetry: true,
                },
                work,
            )?;
        }
        Ok(changed)
    }

    fn pass(
        &mut self,
        arena: &mut GraphArena,
        nodes: &[usize],
        options: GapReduction,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        finish(work)?;
        let mut sorted = nodes.to_vec();
        sorted.sort_by_key(|&node| {
            let record = &arena.ordered_graph.nodes[node];
            (Reverse(record.incident_edges.len()), record.id)
        });
        let reduction = &mut Reduction {
            options,
            cancellation: self.cancellation,
            costs: Some(self.costs),
        };
        let mut changed = false;
        for node in sorted {
            if arena
                .node_to_tree(self.view)
                .is_some_and(|trees| trees.contains_key(&node))
                || arena.node_state[node].hierarchy.is_some()
            {
                continue;
            }
            let prelude_noop = matches!(reduction.prelude(arena, node), Ok((_, None)));
            if prelude_noop && self.noops.replayable() {
                self.noops.replay(work)?;
                changed = true;
                continue;
            }
            self.noops.begin(arena, self.view)?;
            let candidate = self.transaction.clone_geometry_context(work)?;
            if !prelude_noop
                && let Err(error) = reduction.reduce(arena, node, Some(candidate), work)
            {
                self.transaction
                    .commit(arena, self.cancellation, work, |_, _| Err(error))?;
                self.noops.reset();
                continue;
            }
            let unchanged = prelude_noop || self.noops.unchanged(arena, self.view)?;
            if unchanged && self.noops.replayable() {
                self.noops.replay(work)?;
                changed = true;
                continue;
            }
            let start = work.used();
            let accepted = self
                .transaction
                .commit(arena, self.cancellation, work, |_, _| {
                    Ok(PlacementCandidate::Accepted)
                })?
                == PlacementCandidate::Accepted;
            if accepted {
                self.transaction.update_state(arena, work)?;
                changed = true;
            }
            self.noops
                .complete(arena, self.view, unchanged && accepted, work.used() - start)?;
        }
        Ok(changed)
    }
}

struct NoopReplay {
    enabled: bool,
    streak: usize,
    units: i64,
    #[cfg(test)]
    replayed: usize,
    before: GapGeometryImage,
    after: GapGeometryImage,
}

impl NoopReplay {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            streak: 0,
            units: 0,
            #[cfg(test)]
            replayed: 0,
            before: GapGeometryImage::default(),
            after: GapGeometryImage::default(),
        }
    }

    fn begin(&mut self, arena: &GraphArena, view: ViewId) -> Result<(), Error> {
        if self.enabled {
            self.before.capture(arena, view)?;
        }
        Ok(())
    }

    fn unchanged(&mut self, arena: &GraphArena, view: ViewId) -> Result<bool, Error> {
        if !self.enabled {
            return Ok(false);
        }
        self.after.capture(arena, view)?;
        Ok(self.before == self.after)
    }

    fn replayable(&self) -> bool {
        self.enabled && self.streak >= 2
    }

    fn replay(&mut self, work: &mut WorkGuard<'_>) -> Result<(), Error> {
        #[cfg(test)]
        {
            self.replayed += 1;
        }
        work.add(self.units).map_err(WorkError::into_layout_error)
    }

    fn complete(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        eligible: bool,
        units: i64,
    ) -> Result<(), Error> {
        if !eligible || units <= 0 || !self.unchanged(arena, view)? {
            self.reset();
        } else {
            if self.streak > 0 && units != self.units {
                self.streak = 0;
            }
            self.streak += 1;
            self.units = units;
        }
        Ok(())
    }

    fn reset(&mut self) {
        self.streak = 0;
        self.units = 0;
    }
}

fn finish(work: &WorkGuard<'_>) -> Result<(), Error> {
    work.finish().map_err(WorkError::into_layout_error)
}
