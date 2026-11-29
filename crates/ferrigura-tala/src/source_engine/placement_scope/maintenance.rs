// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go.

use std::collections::HashMap;

use super::initialize::point_to_cell;
use super::{
    align_transition_to_source_grid, install_sized_positions, join_sized_positions,
    read_sized_positions,
};
use crate::initialize::Cell;
use crate::layout_graph::source_views::{
    CompactionAxis, CompactionSchedule, GraphArena, RegularCompaction, SourceEdgeAbduction,
    SourceSizelessOptimizer, ViewId,
};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS, WorkGuard};
use crate::sizeless::{HerdFence, TablePorts, source::LocalOperation};
use crate::{Error, Point};

pub(crate) struct LocalMaintenance<'a> {
    view: ViewId,
    root: Option<usize>,
    abductions: &'a [SourceEdgeAbduction],
    compactions: CompactionSchedule,
    optimizer: SourceSizelessOptimizer,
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
                arena.view_mut(view).routing_costs.turn = turn_cost / 2.0;
                read_sized_positions(arena, view, bodies)
            }
            LocalOperation::SizedSetup {
                obstacle_count,
                data,
            } => {
                data.fixed_origin = arena
                    .prepare_sized_optimizer(
                        view,
                        self.root,
                        self.abductions,
                        obstacle_count,
                        cancellation,
                    )
                    .map_err(|error| error.into_layout_error())?;
                data.table_ports = TablePorts::from_source(arena, view)?;
                let slots = &arena.view(view).nodes;
                if slots
                    .iter()
                    .all(|&slot| arena.node_state[slot].long_distance_neighbors.is_empty())
                {
                    data.long_distance = vec![Vec::new(); slots.len()];
                    return Ok(());
                }
                let local: HashMap<_, _> = slots.iter().copied().zip(0..).collect();
                data.long_distance = slots
                    .iter()
                    .map(|&node| {
                        arena.node_state[node]
                            .long_distance_neighbors
                            .iter()
                            .map(|(&peer, requirement)| {
                                Ok((
                                    *local.get(&peer).ok_or(Error::InvalidGraph)?,
                                    [requirement.max_width, requirement.max_height],
                                ))
                            })
                            .collect::<Result<_, Error>>()
                    })
                    .collect::<Result<_, Error>>()?;
                Ok(())
            }
            LocalOperation::SizedCompaction(axis, factor, bodies) => {
                install_sized_positions(arena, view, bodies)?;
                self.compactions.run(
                    arena,
                    RegularCompaction {
                        axis,
                        include_sizes: true,
                        factor,
                        edge_abductions: Some(self.abductions),
                        move_work_limit: MAX_OPTIMIZATION_WORK_UNITS,
                    },
                    cancellation,
                    &mut GraphArena::score_source_compaction,
                )?;
                read_sized_positions(arena, view, bodies)
            }
            LocalOperation::JoinSized(bodies) => {
                join_sized_positions(arena, view, bodies, cancellation, transactions)
            }
            LocalOperation::SyncHerdFences(bodies, fences) => {
                // Placement scoring and the compaction sweeps share the
                // owner graph's fence values at each source refresh.
                if fences.is_empty() {
                    return Ok(());
                }
                install_sized_positions(arena, view, bodies)?;
                arena.sync_source_herd_fences(view)?;
                for (&node, fence) in arena.view(view).nodes.iter().zip(fences) {
                    *fence = arena.herd_assignment(node).and_then(|assignment| {
                        Some(HerdFence {
                            side: assignment.orientation.side()?,
                            coordinate: assignment.value,
                        })
                    });
                }
                Ok(())
            }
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
        self.compactions.run(
            arena,
            RegularCompaction {
                axis,
                include_sizes: false,
                factor: 3.0,
                edge_abductions: None,
                move_work_limit: MAX_OPTIMIZATION_WORK_UNITS,
            },
            cancellation,
            &mut GraphArena::score_source_compaction,
        )?;
        self.optimizer.reset_occupied(arena);
        self.read_grid_positions(arena, positions)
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
