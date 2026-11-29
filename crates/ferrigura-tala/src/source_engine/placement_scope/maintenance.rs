// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go.

use super::initialize::point_to_cell;
use super::{
    align_transition_to_source_grid, install_sized_positions, join_sized_positions,
    read_sized_positions,
};
use crate::initialize::Cell;
use crate::layout_graph::source_views::{
    CompactionAxis, CompactionCost, CompactionSchedule, CompactionScoreRequest, GraphArena,
    RegularCompaction, SourceEdgeAbduction, SourceEdgeLengthOptions, ViewId,
};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS, WorkError, WorkGuard};
use crate::sizeless::source::LocalOperation;
use crate::{Error, Point};

pub(crate) struct LocalMaintenance<'a> {
    view: ViewId,
    abductions: &'a [SourceEdgeAbduction],
    compactions: CompactionSchedule,
}

impl<'a> LocalMaintenance<'a> {
    pub(crate) fn new(view: ViewId, abductions: &'a [SourceEdgeAbduction]) -> Self {
        Self {
            view,
            abductions,
            compactions: CompactionSchedule::new(view),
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
                arena.sync_source_herd_fences(view)?;
                read_sized_positions(arena, view, bodies)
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
                    &mut score_compaction,
                )?;
                read_sized_positions(arena, view, bodies)
            }
            LocalOperation::JoinSized(bodies) => {
                join_sized_positions(arena, view, bodies, cancellation, transactions)?;
                arena.sync_source_herd_fences(view)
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
            &mut score_compaction,
        )?;
        for (&node, position) in arena.view(self.view).nodes.iter().zip(positions) {
            *position = point_to_cell(arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?)?;
        }
        Ok(())
    }
}

fn score_compaction(
    arena: &mut GraphArena,
    request: CompactionScoreRequest<'_>,
    cancellation: Cancellation<'_>,
) -> Result<f64, Error> {
    let node = || match request.nodes {
        [node] => Ok(*node),
        _ => Err(Error::InvalidGraph),
    };
    let abductions = request.edge_abductions;
    let options = |include_node_sizes| SourceEdgeLengthOptions {
        abductions,
        include_node_sizes,
        ..SourceEdgeLengthOptions::POSITIONED
    };
    match request.cost {
        CompactionCost::EdgeLength { include_sizes } => {
            arena.source_nodes_edge_length(request.nodes, options(include_sizes), cancellation)
        }
        CompactionCost::NodeEdgeLength { include_sizes } => {
            arena.source_node_edge_length(node()?, options(include_sizes), cancellation)
        }
        CompactionCost::Symmetry => {
            arena.source_nodes_symmetry(request.nodes, abductions, cancellation)
        }
        CompactionCost::NodeSymmetry => {
            arena.source_node_symmetry(node()?, abductions, cancellation)
        }
        CompactionCost::ColumnCrossing => {
            arena.source_column_crossing_cost(node()?, abductions, cancellation)
        }
    }
    .map_err(WorkError::into_layout_error)
}
