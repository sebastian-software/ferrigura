// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{stages,swap,direct}.go.

use std::cmp::Ordering;

use crate::Error;
use crate::layout_graph::source_views::{
    GraphArena, PlacementCandidate, PlacementTransaction, PlacementTransactionOptions,
    SWAP_NEIGHBORHOOD, SourceEdgeLengthOptions, SwapPositions, ViewId,
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::source_engine::container_direct::{OrientationTrial, direct_axes, mirror_axes};

#[derive(Clone, Copy, Default)]
struct SwapScore {
    local: f64,
    global: f64,
    crossings: i64,
}

impl GraphArena {
    pub(crate) fn source_swap_stuff(
        &mut self,
        view: ViewId,
        trial: Option<&mut OrientationTrial>,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        self.compute_cell_size(view);
        for _ in 0..4 {
            if !self.source_swap_optimize(view, cancellation, work)? {
                break;
            }
        }
        let axes = direct_axes(self, view, None, trial, cancellation)?;
        if axes == [false; 2] {
            return Ok(());
        }
        let options = SourceEdgeLengthOptions::POSITIONED;
        let previous = self
            .source_edge_length(view, options, cancellation)
            .map_err(WorkError::into_layout_error)?;
        let mut transaction = self.begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                ..PlacementTransactionOptions::default()
            },
            work,
        )?;
        let result = transaction.commit(self, cancellation, work, |arena, _| {
            mirror_axes(arena, view, axes, cancellation, |arena, node| {
                arena.position_container_children(node, true)
            })?;
            Ok(PlacementCandidate::Accepted)
        })?;
        if result == PlacementCandidate::Rejected {
            return Ok(());
        }
        match self.source_edge_length(view, options, cancellation) {
            Ok(updated) => {
                if precision_compare(updated, previous).is_gt() {
                    transaction.rollback(self);
                }
                Ok(())
            }
            Err(error) => {
                transaction.rollback(self);
                Err(error.into_layout_error())
            }
        }
    }

    pub(crate) fn source_swap_optimize(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        let mut transaction = self.begin_placement_transaction(
            view,
            PlacementTransactionOptions {
                affect_containers: true,
                stable_structure: true,
                ..PlacementTransactionOptions::default()
            },
            work,
        )?;
        let cell_size = self.view(view).cell_size;
        let mut changed = false;
        let mut candidates = Vec::new();
        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            if self.skip_swap_node(view, node)
                || self.ordered_graph.nodes[node].incident_edges.is_empty()
                    && !self.source_has_leaky_edge(node)
            {
                continue;
            }

            let options = SourceEdgeLengthOptions::POSITIONED;
            let baseline = SwapScore {
                global: self
                    .source_edge_length(view, options, cancellation)
                    .map_err(WorkError::into_layout_error)?,
                local: self
                    .source_swap_node_cost(node, cell_size, cancellation)
                    .map_err(WorkError::into_layout_error)?,
                crossings: self
                    .source_graph_edge_crossings(view, cancellation)
                    .map_err(WorkError::into_layout_error)?,
            };
            let siblings = self
                .containers(view)
                .get(&self.ordered_graph.nodes[node].parent)
                .map_or(&[][..], Vec::as_slice);
            self.nearest_swap_candidates(view, node, siblings, SWAP_NEIGHBORHOOD, &mut candidates)?;
            let mut best_global = f64::INFINITY;
            let mut best_swap = None;
            for &peer in &candidates {
                if peer == node || self.skip_swap_node(view, peer) {
                    continue;
                }
                let plain = self.source_swap_trial(
                    view,
                    [node, peer],
                    SwapPositions::Plain,
                    &mut transaction,
                    cancellation,
                    work,
                )?;
                let aligned = self.source_swap_trial(
                    view,
                    [node, peer],
                    SwapPositions::Aligned,
                    &mut transaction,
                    cancellation,
                    work,
                )?;
                if let Some(mode) = select_swap(plain, aligned, baseline, best_global) {
                    best_global = if mode == SwapPositions::Aligned {
                        aligned.global
                    } else {
                        plain.global
                    };
                    best_swap = Some((peer, mode));
                }
            }
            if let Some((other, mode)) = best_swap {
                let result = transaction.commit(self, cancellation, work, |arena, _| {
                    arena.swap_node_positions(node, other, mode)?;
                    Ok(PlacementCandidate::Accepted)
                })?;
                if result == PlacementCandidate::Rejected {
                    return Err(Error::InvalidGraph);
                }
                transaction.update_state(self, work)?;
                changed = true;
            }
        }
        Ok(changed)
    }

    fn source_swap_trial(
        &mut self,
        view: ViewId,
        [node, peer]: [usize; 2],
        mode: SwapPositions,
        transaction: &mut PlacementTransaction,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<SwapScore, Error> {
        let candidate = transaction.commit(self, cancellation, work, |arena, _| {
            arena.swap_node_positions(node, peer, mode)?;
            Ok(PlacementCandidate::Accepted)
        })?;
        let result = if candidate == PlacementCandidate::Accepted {
            (|| {
                let options = SourceEdgeLengthOptions::POSITIONED;
                // The local value precedes the global trial evaluation in Go.
                let local = self
                    .source_swap_node_cost(node, self.view(view).cell_size, cancellation)
                    .map_err(WorkError::into_layout_error)?;
                let global = self
                    .source_edge_length(view, options, cancellation)
                    .map_err(WorkError::into_layout_error)?;
                let crossings = self
                    .source_graph_edge_crossings(view, cancellation)
                    .map_err(WorkError::into_layout_error)?;
                Ok(SwapScore {
                    local,
                    global,
                    crossings,
                })
            })()
        } else {
            Ok(SwapScore::default())
        };
        transaction.rollback(self);
        result
    }

    fn source_has_leaky_edge(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        if !state.is_container {
            return false;
        }
        self.nested_postorder(node)
            .into_iter()
            .filter(|&child| child != node)
            .any(|child| {
                self.ordered_graph.nodes[child]
                    .incident_edges
                    .iter()
                    .any(|&edge| {
                        let edge = &self.ordered_graph.edges[edge];
                        let other = if edge.from == child {
                            edge.to
                        } else {
                            edge.from
                        };
                        !self.is_descendant_of(other, node)
                    })
            })
    }
}

fn select_swap(
    plain: SwapScore,
    aligned: SwapScore,
    baseline: SwapScore,
    best: f64,
) -> Option<SwapPositions> {
    if plain.global == 0.0 && aligned.global == 0.0 {
        return None;
    }
    let has_local = plain.local != 0.0 || aligned.local != 0.0;
    let mode = match (plain.local != 0.0, aligned.local != 0.0) {
        (true, true) if precision_compare(aligned.local, plain.local).is_lt() => {
            SwapPositions::Aligned
        }
        (true, _) => SwapPositions::Plain,
        (false, true) => SwapPositions::Aligned,
        (false, false)
            if aligned.global == 0.0
                || plain.global != 0.0
                    && precision_compare(plain.global, aligned.global).is_lt() =>
        {
            SwapPositions::Plain
        }
        (false, false) => SwapPositions::Aligned,
    };
    let chosen = if mode == SwapPositions::Aligned {
        aligned
    } else {
        plain
    };
    (chosen.crossings <= baseline.crossings
        && (!has_local || precision_compare(chosen.local, baseline.local).is_lt())
        && precision_compare(chosen.global, baseline.global).is_lt()
        && precision_compare(chosen.global, best).is_lt())
    .then_some(mode)
}

fn precision_compare(a: f64, b: f64) -> Ordering {
    if (a - b).abs() < 0.0001 {
        Ordering::Equal
    } else if a < b {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}
