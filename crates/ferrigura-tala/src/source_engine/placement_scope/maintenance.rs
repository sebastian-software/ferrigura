// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go.

use super::initialize::point_to_cell;
use super::{
    align_transition_to_source_grid, install_sized_positions, join_sized_positions,
    read_sized_positions,
};
use crate::initialize::Cell;
use crate::layout_graph::source_views::{
    GraphArena, SourceEdgeAbduction, ViewId, compaction::CompactionAxis,
    compaction::CompactionPolicy, compaction::CompactionSchedule, compaction::RegularCompaction,
    sized_optimizer::SizedPassOptions, sized_optimizer::SourceSizedOptimizer,
    sizeless_optimizer::SourceSizelessOptimizer,
};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS, WorkGuard};
use crate::sizeless::source::LocalOperation;
use crate::{Error, Point};

pub(crate) struct LocalMaintenance<'a> {
    view: ViewId,
    root: Option<usize>,
    abductions: &'a [SourceEdgeAbduction],
    compactions: CompactionSchedule,
    optimizer: SourceSizelessOptimizer,
    sized: Option<SourceSizedOptimizer>,
    options: Option<OptimizationOptions>,
    compaction_skips: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct OptimizationOptions {
    pub(crate) skip_idle: bool,
    pub(crate) score_memo: bool,
    pub(crate) verify_quiet: bool,
    pub(crate) compaction: CompactionPolicy,
}

#[derive(Default, serde::Serialize)]
pub(crate) struct OptimizationCounts {
    pub(crate) quiet_swaps: u64,
    pub(crate) quiet_transposes: u64,
    pub(crate) compaction_skips: u64,
    pub(crate) memo_checks: u64,
    pub(crate) memo_lower_bounds: u64,
    pub(crate) mismatches: u64,
}

impl<'a> LocalMaintenance<'a> {
    pub(crate) fn new(
        view: ViewId,
        root: Option<usize>,
        abductions: &'a [SourceEdgeAbduction],
        optimizer: SourceSizelessOptimizer,
    ) -> Self {
        Self {
            view,
            root,
            abductions,
            compactions: CompactionSchedule::new(view),
            optimizer,
            sized: None,
            options: None,
            compaction_skips: 0,
        }
    }

    pub(crate) fn with_optimization(mut self, options: OptimizationOptions) -> Self {
        self.options = Some(options);
        self.compactions = self.compactions.with_policy(options.compaction);
        self
    }

    pub(crate) fn record_optimization(&self, counts: &mut OptimizationCounts) {
        counts.compaction_skips += self.compaction_skips;
        counts.mismatches += self.compactions.mismatches;
        if let Some(sized) = &self.sized {
            if let Some(observation) = sized.quiet_observation() {
                counts.quiet_swaps += observation.swaps;
                counts.quiet_transposes += observation.transposes;
                counts.mismatches += observation.mismatches;
            }
            let verification = sized.memo_verification();
            counts.memo_checks += verification.hits;
            counts.memo_lower_bounds += verification.lower_bounds;
            counts.mismatches += verification.mismatches;
        }
    }

    pub(crate) fn apply(
        &mut self,
        arena: &mut GraphArena,
        operation: LocalOperation<'_>,
        cancellation: Cancellation<'_>,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let view = self.view;
        match operation {
            LocalOperation::GridPass {
                positions,
                temperature,
                rng,
            } => {
                self.optimizer
                    .optimize(arena, temperature, rng, cancellation)?;
                self.read_grid_positions(arena, positions)
            }
            LocalOperation::GridCompaction(axis, positions) => {
                self.compact_grid(arena, axis, positions, cancellation)
            }
            LocalOperation::SizedTransition(bodies) => {
                install_sized_positions(arena, view, bodies)?;
                for axis in [CompactionAxis::Horizontal, CompactionAxis::Vertical] {
                    arena.compact_source_transition(view, axis, true, 3.0, cancellation)?;
                }
                align_transition_to_source_grid(arena, view)?;
                let turn_cost = arena.source_turn_cost(view);
                arena.view_mut(view).routing_costs_mut().turn = turn_cost / 2.0;
                read_sized_positions(arena, view, bodies)
            }
            LocalOperation::SizedSetup { obstacle_count } => {
                let fixed_origin = arena
                    .prepare_sized_optimizer(
                        view,
                        self.root,
                        self.abductions,
                        obstacle_count,
                        cancellation,
                    )
                    .map_err(|error| error.into_layout_error())?;
                self.sized = Some(if let Some(options) = self.options {
                    SourceSizedOptimizer::new(view, fixed_origin, options.score_memo)
                        .observe_quiet(options.verify_quiet)
                } else {
                    SourceSizedOptimizer::new(view, fixed_origin, true)
                });
                Ok(())
            }
            LocalOperation::SizedPass {
                bodies,
                temperature,
                obstacles,
                rng,
                changed,
            } => {
                *changed = self
                    .sized
                    .as_mut()
                    .ok_or(Error::InvalidGraph)?
                    .optimize(
                        arena,
                        SizedPassOptions {
                            cache_checked_positions: true,
                            temperature,
                            abductions: Some(self.abductions),
                            obstacles,
                            cancellation,
                        },
                        rng,
                        transactions,
                    )
                    .map_err(|error| error.into_layout_error())?;
                read_sized_positions(arena, view, bodies)
            }
            LocalOperation::BeginSizedExternalChanges => {
                self.sized
                    .as_mut()
                    .ok_or(Error::InvalidGraph)?
                    .begin_external_changes(arena);
                Ok(())
            }
            LocalOperation::EndSizedExternalChanges => {
                self.sized
                    .as_mut()
                    .ok_or(Error::InvalidGraph)?
                    .end_external_changes(arena);
                Ok(())
            }
            LocalOperation::SizedCompaction(axis, factor, bodies) => {
                install_sized_positions(arena, view, bodies)?;
                self.run_compaction(
                    arena,
                    RegularCompaction {
                        axis,
                        include_sizes: true,
                        factor,
                        edge_abductions: Some(self.abductions),
                        move_work_limit: MAX_OPTIMIZATION_WORK_UNITS,
                    },
                    cancellation,
                )?;
                read_sized_positions(arena, view, bodies)
            }
            LocalOperation::JoinSized(bodies) => {
                join_sized_positions(arena, view, bodies, cancellation, transactions)
            }
            LocalOperation::SyncHerdFences => arena.sync_source_herd_fences(view),
        }
    }

    fn compact_grid(
        &mut self,
        arena: &mut GraphArena,
        axis: CompactionAxis,
        positions: &mut [Cell],
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        if arena.view(self.view).nodes.len() != positions.len() {
            return Err(Error::InvalidGraph);
        }
        for (index, &(x, y)) in positions.iter().enumerate() {
            let node = arena.view(self.view).nodes[index];
            arena.move_node_to(
                node,
                Point {
                    x: f64::from(x),
                    y: f64::from(y),
                },
            )?;
        }
        self.run_compaction(
            arena,
            RegularCompaction {
                axis,
                include_sizes: false,
                factor: 3.0,
                edge_abductions: None,
                move_work_limit: MAX_OPTIMIZATION_WORK_UNITS,
            },
            cancellation,
        )?;
        self.optimizer.reset_occupied(arena);
        self.read_grid_positions(arena, positions)
    }

    fn run_compaction(
        &mut self,
        arena: &mut GraphArena,
        request: RegularCompaction<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let skipped = self.compactions.run(
            arena,
            request,
            cancellation,
            &mut GraphArena::score_source_compaction,
        )?;
        if self.options.is_some() {
            self.compaction_skips += u64::from(skipped);
        }
        Ok(())
    }

    fn read_grid_positions(&self, arena: &GraphArena, positions: &mut [Cell]) -> Result<(), Error> {
        if arena.view(self.view).nodes.len() != positions.len() {
            return Err(Error::InvalidGraph);
        }
        for (&node, position) in arena.view(self.view).nodes.iter().zip(positions) {
            *position = point_to_cell(arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?)?;
        }
        Ok(())
    }
}
