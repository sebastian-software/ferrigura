// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/gapreduction.go.

use std::collections::HashSet;

use super::{
    GraphArena, PlacementCandidate, PlacementCostRollback, PlacementTransaction,
    PlacementTransactionOptions, ViewId, compaction::CompactionAxis,
    scoring::SourceEdgeLengthOptions,
};
use crate::geometry::Box;
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

mod geometry;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
mod stage;

const LARGE_GAP_THRESHOLD: f64 = 0.5;
const IDEAL_GAP: f64 = 150.0;
const PRECISION: f64 = 0.0001;

#[derive(Clone, Copy)]
pub(crate) enum GapDirection {
    Forward,
    Backward,
}

impl GapDirection {
    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::Forward => Self::Backward,
            Self::Backward => Self::Forward,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GapReduction {
    pub(crate) axis: CompactionAxis,
    pub(crate) direction: GapDirection,
    pub(crate) recover_symmetry: bool,
}

impl GraphArena {
    pub(crate) fn reduce_source_gap(
        &mut self,
        node: usize,
        options: GapReduction,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(bool, f64), Error> {
        Reduction {
            options,
            cancellation,
            costs: None,
        }
        .reduce(self, node, None, work)
    }
}

struct Reduction<'c, 'a> {
    options: GapReduction,
    cancellation: Cancellation<'c>,
    costs: Option<&'a mut PlacementCostRollback>,
}

impl Reduction<'_, '_> {
    fn reduce(
        &mut self,
        arena: &mut GraphArena,
        node: usize,
        mut transaction: Option<PlacementTransaction>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(bool, f64), Error> {
        let (view, Some(mut nearest)) = self.prelude(arena, node)? else {
            return Ok((false, 0.0));
        };
        if std::iter::successors(arena.ordered_graph.nodes[nearest].parent, |&slot| {
            arena.ordered_graph.nodes[slot].parent
        })
        .any(|slot| arena.ordered_graph.nodes[slot].fixed_top_left.is_some())
        {
            return Ok((false, 0.0));
        }

        let mut excluded = self.excluded_siblings(arena, view, node, nearest);
        let between = self
            .options
            .nearest_between(arena, view, node, nearest, &excluded)?;
        excluded.extend(
            arena
                .view(view)
                .nodes
                .iter()
                .copied()
                .filter(|&slot| arena.ordered_graph.nodes[slot].fixed_top_left.is_some()),
        );
        let connected = arena.source_connected_node_set(view, nearest, &excluded);
        if let Some(between) = between {
            nearest = between;
        }
        if let Some(costs) = &mut self.costs {
            costs.capture(arena, work)?;
        }

        let old_score = self.score(arena, view)?;
        let candidates = self
            .options
            .pull_candidates(arena, view, node, nearest, &connected)?;
        let mut score = old_score;
        let mut backward = None;
        let scope = arena.owning_container(nearest);
        for candidate in candidates {
            let Some(candidate) =
                std::iter::successors(Some(candidate), |&slot| arena.owning_container(slot))
                    .find(|&slot| arena.owning_container(slot) == scope)
            else {
                continue;
            };
            let gap = self
                .options
                .gap(body(arena, candidate)?, body(arena, nearest)?);
            if gap <= LARGE_GAP_THRESHOLD * arena.view(view).cell_size {
                continue;
            }
            let delta = self.options.offset(IDEAL_GAP - gap);
            if delta == 0.0 {
                continue;
            }

            let trial = ready(&mut transaction, arena, view, work)?;
            let context = trial.preserve_geometry_context();
            let mut candidate_score = 0.0;
            let mut non_improving = false;
            let accepted =
                trial.commit(arena, self.cancellation, work, |arena, work| {
                    let delta = self.options.displacement(delta);
                    for &moved in &connected {
                        let point = arena.node_state[moved]
                            .top_left
                            .as_mut()
                            .ok_or(Error::InvalidGraph)?;
                        point.x += delta.x;
                        point.y += delta.y;
                    }
                    arena.sync_source_clusters(view)?;
                    arena.sync_source_sequences(view)?;
                    candidate_score = self.score(arena, view)?;
                    if self.options.recover_symmetry {
                        if backward.is_none() {
                            backward = Some(context.transaction(work)?);
                        }
                        let backward = backward
                            .as_mut()
                            .expect("backward transaction is available");
                        backward.update_state(arena, work)?;
                        let mirrored = backward.clone_geometry_context(work)?;
                        let result =
                            backward.commit(arena, self.cancellation, work, |arena, work| {
                                let (moved, mirrored_score) = Reduction {
                                    options: self.options.opposite(),
                                    cancellation: self.cancellation,
                                    costs: self.costs.as_deref_mut(),
                                }
                                .reduce(arena, node, Some(mirrored), work)?;
                                Ok(
                                    if moved
                                        && mirrored_score < candidate_score
                                        && mirrored_score < old_score
                                    {
                                        PlacementCandidate::Accepted
                                    } else {
                                        PlacementCandidate::Rejected
                                    },
                                )
                            })?;
                        if result == PlacementCandidate::Accepted {
                            return Ok(result);
                        }
                    }
                    non_improving = candidate_score >= old_score;
                    Ok(if non_improving {
                        PlacementCandidate::Rejected
                    } else {
                        PlacementCandidate::Accepted
                    })
                })?;
            match accepted {
                PlacementCandidate::Accepted => {
                    score = candidate_score;
                    trial.update_state(arena, work)?;
                    break;
                }
                PlacementCandidate::Rejected if non_improving => break,
                PlacementCandidate::Rejected => {}
            }
        }

        let record = &arena.ordered_graph.nodes[node];
        if record.parent.is_some()
            && record.parent != arena.ordered_graph.nodes[nearest].parent
            && record.fixed_top_left.is_none()
        {
            let mut moving = node;
            while arena.owning_container(moving) != scope {
                let parent = arena.ordered_graph.nodes[moving]
                    .parent
                    .ok_or(Error::InvalidGraph)?;
                let owner = arena.node_state[moving].graph.ok_or(Error::InvalidGraph)?;
                let moving_box = body(arena, moving)?;
                let inner = arena
                    .source_shape_kind(parent)
                    .rounded_inner_box(body(arena, parent)?);
                let gap = self.options.container_gap(moving_box, inner);
                let padding =
                    arena.container_padding(owner, Some(parent), true)[self.options.side()];
                let delta = self.options.offset(gap - padding);
                if gap > LARGE_GAP_THRESHOLD * arena.view(owner).cell_size && delta != 0.0 {
                    let trial = ready(&mut transaction, arena, owner, work)?;
                    if let Some(moved_score) =
                        self.move_to_side(arena, owner, trial, moving, delta, score, work)?
                    {
                        score = moved_score;
                    } else if let Some(delta) = self.options.sibling_delta(arena, owner, moving)?
                        && let Some(moved_score) =
                            self.move_to_side(arena, owner, trial, moving, delta, score, work)?
                    {
                        score = moved_score;
                        trial.update_state(arena, work)?;
                    }
                }
                moving = arena.owning_container(moving).ok_or(Error::InvalidGraph)?;
                if arena.ordered_graph.nodes[moving].parent.is_none() {
                    break;
                }
            }
        }
        Ok((score != old_score, score))
    }

    fn prelude(
        &self,
        arena: &mut GraphArena,
        node: usize,
    ) -> Result<(ViewId, Option<usize>), Error> {
        if self.cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        let view = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        if arena.view(view).cell_size == 0.0 {
            arena.compute_cell_size(view);
        }
        Ok((view, self.options.nearest_connected(arena, node)?))
    }

    fn excluded_siblings(
        &self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        nearest: usize,
    ) -> Vec<usize> {
        let mut excluded = vec![node];
        let Some(herd) = arena.node_state[node].herd else {
            return excluded;
        };
        let orientation = arena.herd_records[herd.0].orientation;
        let parent = arena.ordered_graph.nodes[node].parent;
        if let Some(siblings) = arena.containers(view).get(&parent) {
            excluded.extend(siblings.iter().copied().filter(|&sibling| {
                sibling != node
                    && arena.node_state[sibling].herd.is_some_and(|sibling_herd| {
                        arena.herd_records[sibling_herd.0].orientation == orientation
                    })
                    && !arena.is_descendant_of(nearest, sibling)
            }));
        }
        excluded
    }

    fn score(&self, arena: &mut GraphArena, view: ViewId) -> Result<f64, Error> {
        arena
            .source_edge_length(
                view,
                SourceEdgeLengthOptions {
                    penalize_direction: false,
                    ..SourceEdgeLengthOptions::POSITIONED
                },
                self.cancellation,
            )
            .map_err(crate::Error::from_cancellation)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one trial uses the current owner and its inherited guard"
    )]
    fn move_to_side(
        &self,
        arena: &mut GraphArena,
        view: ViewId,
        trial: &mut PlacementTransaction,
        node: usize,
        delta: f64,
        score: f64,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<f64>, Error> {
        let result = trial.commit(arena, self.cancellation, work, |arena, _| {
            arena.move_node_with_children(node, self.options.displacement(delta))?;
            Ok(PlacementCandidate::Accepted)
        })?;
        if result == PlacementCandidate::Rejected {
            return Ok(None);
        }
        match self.score(arena, view) {
            Ok(moved) if moved < score && (moved - score).abs() >= PRECISION => Ok(Some(moved)),
            result => {
                trial.rollback(arena);
                result.map(|_| None)
            }
        }
    }
}

fn ready<'a>(
    transaction: &'a mut Option<PlacementTransaction>,
    arena: &mut GraphArena,
    view: ViewId,
    work: &mut WorkGuard<'_>,
) -> Result<&'a mut PlacementTransaction, Error> {
    match transaction {
        Some(trial) => trial.update_state(arena, work)?,
        None => {
            *transaction = Some(arena.begin_placement_transaction(
                view,
                PlacementTransactionOptions {
                    affect_containers: true,
                    ..PlacementTransactionOptions::default()
                },
                work,
            )?);
        }
    }
    Ok(transaction
        .as_mut()
        .expect("placement transaction is available"))
}

fn body(arena: &GraphArena, node: usize) -> Result<Box, Error> {
    arena.node_box(node)?.ok_or(Error::InvalidGraph)
}
