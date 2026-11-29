// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{sized_optimizer,optimizer_quiet}.go.

#[cfg(test)]
mod bookkeeping;
mod matrix;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
pub use matrix::{SourceSizedMatrixInput, source_sized_memo_matrix};
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceSizedPassInput, source_sized_pass_checkpoint};

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::optimizer_geometry::{
    GuardedOptimizerError,
    candidates::{SizedCandidateRequest, SizedCandidatesScratch},
    score_memo::{MemoVerification, SizedScoreMemo, SizedScoring},
    sized_median::{SizedMedianRequest, SizedMedianScratch},
    sized_move::{SizedMoveOutcome, SizedMoveRequest, SizedMoveScratch},
    sized_swap::{SizedSwapRequest, SizedSwapScratch},
    spatial_index::{NearestPlacement, OptimizerSpatialIndex},
};
use super::optimizer_snapshot::OptimizerMutationSnapshot;
use super::{GraphArena, SourceEdgeAbduction, ViewId, optimizer_image::OptimizerGraphImage};
use crate::geometry::Box;
use crate::go_rand::GoRand;
use crate::layout_graph::{MAX_EDGES, MAX_NODES};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS, OptimizationWorkGuard, WorkGuard};
use crate::sizeless::CheckedOffsets;
use crate::{Error, Point};

#[derive(Clone, Copy)]
pub(crate) struct SizedPassOptions<'a> {
    pub(crate) temperature: f64,
    pub(crate) abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(crate) obstacles: &'a [Box],
    pub(crate) cancellation: Cancellation<'a>,
    pub(crate) cache_checked_positions: bool,
}

pub(crate) struct SourceSizedOptimizer {
    view: ViewId,
    fixed_origin: Option<Point>,
    snapshot: OptimizerMutationSnapshot,
    median: SizedMedianScratch,
    spatial: OptimizerSpatialIndex,
    points: SizedCandidatesScratch,
    movement: SizedMoveScratch,
    swap: SizedSwapScratch,
    checked: CheckedOffsets,
    order: Vec<usize>,
    skipped_swap_order: Vec<usize>,
    scores: SizedScoreMemo,
    quiet: Vec<QuietNode>,
    quiet_observation: Option<QuietSearchObservation>,
    image: OptimizerGraphImage,
    image_at: Option<(u64, u64)>,
    herd_values: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    version: u64,
    clock: u64,
    turn: u64,
    crossing: u64,
}

#[derive(Default)]
pub(crate) struct QuietSearchObservation {
    pub(crate) swaps: u64,
    pub(crate) transposes: u64,
    pub(crate) mismatches: u64,
    verify: bool,
}

#[derive(Clone, Default)]
struct QuietNode {
    node: Option<usize>,
    no_swap: Option<Stamp>,
    no_transpose: Option<Stamp>,
}

impl SourceSizedOptimizer {
    pub(crate) fn new(view: ViewId, fixed_origin: Option<Point>, memo_enabled: bool) -> Self {
        Self {
            view,
            fixed_origin,
            snapshot: OptimizerMutationSnapshot::default(),
            median: SizedMedianScratch::default(),
            spatial: OptimizerSpatialIndex::default(),
            points: SizedCandidatesScratch::default(),
            movement: SizedMoveScratch::default(),
            swap: SizedSwapScratch::default(),
            checked: CheckedOffsets::default(),
            order: Vec::new(),
            skipped_swap_order: Vec::new(),
            scores: SizedScoreMemo::new(memo_enabled),
            quiet: Vec::new(),
            quiet_observation: None,
            image: OptimizerGraphImage::default(),
            image_at: None,
            herd_values: Vec::new(),
        }
    }

    pub(crate) fn observe_quiet(mut self, verify: bool) -> Self {
        self.quiet_observation = Some(QuietSearchObservation {
            verify,
            ..Default::default()
        });
        self.scores.observe_verification(verify);
        self
    }

    pub(crate) fn quiet_observation(&self) -> Option<&QuietSearchObservation> {
        self.quiet_observation.as_ref()
    }

    pub(crate) fn memo_verification(&self) -> MemoVerification {
        self.scores.verification()
    }

    pub(crate) fn optimize(
        &mut self,
        arena: &mut GraphArena,
        options: SizedPassOptions<'_>,
        rng: &mut GoRand,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        transactions.finish()?;
        let mut work = OptimizationWorkGuard::new(
            options.cancellation,
            "LocalOptimize",
            MAX_OPTIMIZATION_WORK_UNITS,
        )?;
        self.optimize_transaction(arena, options, rng, transactions, &mut work)
    }

    fn optimize_transaction(
        &mut self,
        arena: &mut GraphArena,
        options: SizedPassOptions<'_>,
        rng: &mut GoRand,
        transactions: &mut WorkGuard<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let mut started = false;
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.snapshot.capture(arena, self.view, work)?;
            started = true;
            self.spatial.start_pass(options.cancellation);
            let changed = self.optimize_guarded(arena, options, rng, transactions, work)?;
            work.finish()?;
            Ok(changed)
        }));
        if started && !matches!(result, Ok(Ok(_))) {
            self.snapshot.restore(arena);
            self.invalidate();
        }
        self.snapshot.release();
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn optimize_guarded(
        &mut self,
        arena: &mut GraphArena,
        options: SizedPassOptions<'_>,
        rng: &mut GoRand,
        transactions: &mut WorkGuard<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let count = arena.view(self.view).nodes.len();
        if count > MAX_NODES {
            return Err(Error::WorkLimit.into());
        }
        self.order.clear();
        for index in 0..count {
            work.step()?;
            self.order.push(index);
        }
        rng.shuffle(&mut self.order, || work.step())?;
        let mut changed = false;
        for offset in 0..count {
            work.step()?;
            let graph_index = self.order[offset];
            let node = arena.view(self.view).nodes[graph_index];
            if !can_optimize(arena, self.view, node, work)? {
                continue;
            }
            self.median
                .factor_children(node, options.abductions.unwrap_or(&[]), work)?;
            let input = SizedMedianRequest {
                view: self.view,
                node,
                abductions: options.abductions.unwrap_or(&[]),
                temperature: options.temperature,
            };
            let point = self.median.candidate_point(arena, input, rng, work)?;
            self.spatial.rebuild(arena, self.view, work)?;
            if options.cache_checked_positions && count > 10 {
                self.checked.clear();
            }
            let moved = self.try_placement(arena, input, options, point, rng, work)?;
            self.record_move(node, &moved);
            if moved.moved {
                self.sync_herds(arena, work)?;
                changed = true;
                continue;
            }
            let stamp = self.stamp(arena);
            if stamp.is_some() {
                if self.quiet.len() != count {
                    self.quiet.clear();
                    self.quiet.resize(count, QuietNode::default());
                }
                if self.quiet[graph_index].node != Some(node) {
                    self.quiet[graph_index] = QuietNode {
                        node: Some(node),
                        ..Default::default()
                    };
                }
            }
            let known_no_swap = stamp.is_some() && self.quiet[graph_index].no_swap == stamp;
            let verify_no_swap = known_no_swap
                && self.quiet_observation.as_mut().is_some_and(|observation| {
                    observation.swaps += 1;
                    observation.verify
                });
            let swap = if known_no_swap && !verify_no_swap {
                self.skipped_swap_order.resize(count, 0);
                rng.shuffle(&mut self.skipped_swap_order, || work.step())?;
                None
            } else {
                let swap = self.swap.best_candidate(
                    arena,
                    &mut self.spatial,
                    SizedSwapRequest {
                        view: self.view,
                        node,
                        abductions: options.abductions,
                        current: moved.current_score,
                    },
                    rng,
                    SizedScoring {
                        cancellation: options.cancellation,
                        memo: Some(&mut self.scores),
                    },
                    work,
                )?;
                if verify_no_swap {
                    if let Some(observation) = &mut self.quiet_observation {
                        observation.mismatches += u64::from(swap.is_some());
                    }
                } else if swap.is_none() && stamp.is_some() && stamp == self.stamp(arena) {
                    self.quiet[graph_index].no_swap = stamp;
                }
                swap
            };
            if let Some(peer) = swap {
                self.commit_swap(arena, [node, peer], work)?;
                changed = true;
                continue;
            }
            let known_no_transpose =
                stamp.is_some() && self.quiet[graph_index].no_transpose == stamp;
            let verify_no_transpose = known_no_transpose
                && self.quiet_observation.as_mut().is_some_and(|observation| {
                    observation.transposes += 1;
                    observation.verify
                });
            if !known_no_transpose || verify_no_transpose {
                charge_transpose(arena, self.view, node, options.abductions, work)?;
                let turned = self.transpose_tracked(arena, node, options, transactions)?;
                work.step()?;
                let unchanged = stamp.is_some() && stamp == self.stamp(arena);
                if !turned && unchanged {
                    self.quiet[graph_index].no_transpose = stamp;
                } else if let Some(observation) = &mut self.quiet_observation {
                    observation.mismatches += u64::from(verify_no_transpose);
                }
                if turned {
                    changed = true;
                    continue;
                }
            }
            if options.temperature != 0.0
                && let Some(spokes) = arena.hubs(self.view).get(&node).cloned()
            {
                self.research_hub(arena, input, options, &spokes, rng, work)?;
            }
        }
        work.finish()?;
        Ok(changed)
    }

    fn record_move(&mut self, node: usize, outcome: &SizedMoveOutcome) {
        if outcome.moved || !outcome.exact {
            self.scores.moved(node);
        }
    }

    fn commit_swap(
        &mut self,
        arena: &mut GraphArena,
        pair: [usize; 2],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        self.invalidate();
        self.swap.commit(arena, pair, work)?;
        self.sync_herds(arena, work)
    }

    fn transpose_tracked(
        &mut self,
        arena: &mut GraphArena,
        node: usize,
        options: SizedPassOptions<'_>,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        if self.scores.enabled && self.image_at != Some((self.scores.version, self.scores.clock)) {
            self.image.capture(arena, self.view);
            self.image_at = Some((self.scores.version, self.scores.clock));
        }
        let before = transactions.used();
        let turned = arena.transpose_source_node(
            self.view,
            node,
            options.abductions,
            options.cancellation,
            transactions,
        )?;
        if turned
            || !self.scores.enabled
            || (transactions.used() != before && !self.image.unchanged(arena, self.view))
        {
            self.invalidate();
        }
        Ok(turned)
    }

    fn research_hub(
        &mut self,
        arena: &mut GraphArena,
        input: SizedMedianRequest<'_>,
        options: SizedPassOptions<'_>,
        spokes: &[usize],
        rng: &mut GoRand,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let node = input.node;
        let suppressed = suppress_spokes(arena, node, spokes, work)?;
        let original = std::mem::replace(
            &mut arena.ordered_graph.nodes[node].incident_edges,
            suppressed,
        );
        self.scores.suspended = true;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let point = self.median.candidate_point(arena, input, rng, work)?;
            self.try_placement(arena, input, options, point, rng, work)
        }));
        arena.ordered_graph.nodes[node].incident_edges = original;
        self.scores.suspended = false;
        let second = match result {
            Ok(result) => result?,
            Err(payload) => resume_unwind(payload),
        };
        self.record_move(node, &second);
        Ok(())
    }

    fn try_placement(
        &mut self,
        arena: &mut GraphArena,
        input: SizedMedianRequest<'_>,
        options: SizedPassOptions<'_>,
        point: Point,
        rng: &mut GoRand,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<SizedMoveOutcome, GuardedOptimizerError> {
        let minimize_self = self.median.protruding.is_empty();
        let nearest = self.spatial.closest_unoccupied(
            arena,
            NearestPlacement {
                view: self.view,
                node: input.node,
                median: point,
                fixed_origin: self.fixed_origin,
                minimize_self,
            },
            (options.cache_checked_positions && arena.view(self.view).nodes.len() > 10)
                .then_some(&mut self.checked),
            work,
        )?;
        let candidates = self.points.generate(
            arena,
            SizedCandidateRequest {
                view: self.view,
                node: input.node,
                median: point,
                fixed_origin: self.fixed_origin,
                nearest,
                minimize_self,
            },
            work,
        )?;
        rng.shuffle(candidates, || work.step())?;
        self.movement.move_best(
            arena,
            &mut self.spatial,
            SizedMoveRequest {
                view: self.view,
                node: input.node,
                abductions: options.abductions,
                obstacles: options.obstacles,
                fixed_origin: self.fixed_origin,
                must_improve: options.temperature == 0.0,
            },
            candidates,
            SizedScoring {
                cancellation: options.cancellation,
                memo: Some(&mut self.scores),
            },
            work,
        )
    }

    fn stamp(&self, arena: &GraphArena) -> Option<Stamp> {
        (self.scores.enabled && !self.scores.suspended).then(|| {
            let costs = arena.view(self.view).routing_costs();
            Stamp {
                version: self.scores.version,
                clock: self.scores.clock,
                turn: costs.turn.to_bits(),
                crossing: costs.crossing.to_bits(),
            }
        })
    }

    fn invalidate(&mut self) {
        self.scores.invalidate();
        self.image_at = None;
    }

    pub(crate) fn begin_external_changes(&mut self, arena: &GraphArena) {
        if self.scores.enabled {
            self.image.capture(arena, self.view);
            self.image_at = Some((self.scores.version, self.scores.clock));
        }
    }

    pub(crate) fn end_external_changes(&mut self, arena: &GraphArena) {
        if self.scores.enabled
            && (self.image_at != Some((self.scores.version, self.scores.clock))
                || !self.image.unchanged(arena, self.view))
        {
            self.invalidate();
        }
    }

    fn sync_herds(
        &mut self,
        arena: &mut GraphArena,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let nodes = arena.view(self.view).nodes.len() as u64;
        work.add_product(nodes, nodes + 1)?;
        work.add(arena.view(self.view).edges.len() as u64)?;
        self.herd_values.clear();
        let values = |arena: &GraphArena| {
            arena
                .view(self.view)
                .nodes
                .iter()
                .filter_map(|&node| arena.herd_assignment(node).map(|herd| herd.value.to_bits()))
                .collect::<Vec<_>>()
        };
        if self.scores.enabled {
            self.herd_values = values(arena);
        }
        arena.sync_source_herd_fences(self.view)?;
        if self.scores.enabled && self.herd_values != values(arena) {
            self.invalidate();
        }
        work.finish()?;
        Ok(())
    }
}

fn can_optimize(
    arena: &GraphArena,
    view: ViewId,
    node: usize,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<bool, GuardedOptimizerError> {
    let body = arena
        .ordered_graph
        .nodes
        .get(node)
        .ok_or(Error::InvalidGraph)?;
    let state = arena.node_state.get(node).ok_or(Error::InvalidGraph)?;
    if state.top_left.is_none() {
        return Err(Error::InvalidGraph.into());
    }
    let max = 100.0 * arena.view(view).cell_size;
    if body.fixed_top_left.is_some() || body.width > max || body.height > max {
        return Ok(false);
    }
    if body.incident_edges.is_empty() {
        let mut attached = false;
        for &near in &state.nears {
            work.step()?;
            if arena.optimizer_is_descendant_of(Some(near), body.parent, work)? {
                attached = true;
                break;
            }
        }
        if !attached {
            return Ok(false);
        }
    }
    Ok(!arena
        .node_to_tree(view)
        .is_some_and(|trees| trees.contains_key(&node)))
}

fn charge_transpose(
    arena: &GraphArena,
    view: ViewId,
    node: usize,
    abductions: Option<&[SourceEdgeAbduction]>,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<(), GuardedOptimizerError> {
    let graph = arena.view(view);
    let abducted = abductions.unwrap_or(&[]);
    if arena.node_state[node].graph.is_none() {
        return Err(Error::InvalidGraph.into());
    }
    if graph.nodes.len() > MAX_NODES || graph.edges.len() > MAX_EDGES || abducted.len() > MAX_EDGES
    {
        return Err(Error::WorkLimit.into());
    }
    for _ in abducted {
        work.step()?;
    }
    let body = &arena.ordered_graph.nodes[node];
    if arena.node_state[node].hierarchy.is_some()
        || body.fixed_top_left.is_some()
        || !(1..=2).contains(&body.incident_edges.len())
        || arena
            .node_to_tree(view)
            .is_some_and(|trees| trees.contains_key(&node))
        || arena.trees(view).contains_key(&Some(node))
    {
        work.step()?;
        return Ok(());
    }
    let nodes = 1 + graph.nodes.len() as u64;
    let edges = 1 + graph.edges.len() as u64;
    let abduction_count = 1 + abducted.len() as u64;
    for _ in 0..6 {
        work.add(nodes + edges + abduction_count)?;
    }
    for _ in 0..5 {
        if abductions.is_none() {
            work.add_product(nodes, edges)?;
            work.add_product(edges, edges)?;
        } else {
            work.add_product(
                1 + body.incident_edges.len() as u64,
                nodes + abduction_count,
            )?;
        }
    }
    for _ in 0..4 {
        work.add_product(nodes, nodes)?;
    }
    Ok(())
}

fn suppress_spokes(
    arena: &GraphArena,
    node: usize,
    spokes: &[usize],
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Vec<usize>, GuardedOptimizerError> {
    let incidence = &arena.ordered_graph.nodes[node].incident_edges;
    if spokes.len() > MAX_NODES || incidence.len() > MAX_EDGES {
        return Err(Error::WorkLimit.into());
    }
    let mut removed = vec![false; incidence.len()];
    for &spoke in spokes {
        work.step()?;
        for (&slot, removed) in incidence.iter().zip(&mut removed) {
            work.step()?;
            if *removed {
                continue;
            }
            let edge = arena
                .ordered_graph
                .edges
                .get(slot)
                .ok_or(Error::InvalidGraph)?;
            let peer = if edge.from == node {
                edge.to
            } else if edge.to == node {
                edge.from
            } else {
                return Err(Error::InvalidGraph.into());
            };
            if peer == spoke {
                *removed = true;
                break;
            }
        }
    }
    let mut filtered = Vec::with_capacity(incidence.len());
    for (&edge, removed) in incidence.iter().zip(removed) {
        work.step()?;
        if !removed {
            filtered.push(edge);
        }
    }
    Ok(filtered)
}
