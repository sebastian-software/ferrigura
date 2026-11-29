// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/{sized_optimizer,optimization_guard,types}.go.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::layout_graph::placement_frames::FrameAbduction;

use super::sized_cost::{EdgeCost, ScoreBound};
use super::transition::{
    Spacing, Transition, overlaps_at_with_source, prepare_transition, within_overlap_prefilter,
};
use super::{
    GridPlacementLimit, MAX_OPTIMIZATION_WORK, MAX_SEARCH_DISTANCE, PlacementOrder, Work,
    order_ranks, ordered_nears, placement_adjacency,
};
use crate::geometry::Box;
use crate::go_rand::GoRand;
use crate::layout_graph::HerdSide;
use crate::limits::Cancellation;
use crate::{Error, Graph, NodeGeometry, Point};

mod adjustments;
pub(super) mod checked_offsets;
mod compaction;
mod frames;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use self::frames::{ScopedCosts, optimize_scoped_bodies};
mod join;
pub mod source;

pub use compaction::{
    SizedStep, first_sized_compaction, optimize_sized_phase, optimize_sized_with_proximity,
    sized_phase_snapshots,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use compaction::{
    optimize_sized_with_cluster_candidates, optimize_sized_with_loop_corners,
    sized_phase_snapshots_with_clusters,
};
pub use frames::{
    FrameScoring, first_sized_candidates_with_frames, first_sized_frame_edge_costs,
    optimize_sized_frames,
};

#[cfg(test)]
mod tests;

pub(crate) const MAX_PLACEMENT_CANDIDATES: usize = 1_000_000;
const MAX_MOVABLE_CELLS: f64 = 100.0;
const CONTAINER_PADDING: f64 = 60.0;

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct SizedCandidates {
    pub node: String,
    pub median: Point,
    pub distance: i32,
    pub points: Vec<Point>,
}

/// Returns the first sized optimizer search, using the remaining Go random stream.
///
/// # Errors
/// Returns an error if the flat rectangular component is unsupported or outside
/// the bounded placement search.
pub fn first_sized_candidates(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<SizedCandidates, Error> {
    first_sized_candidates_with_clusters(graph, seed, order, &[])
}

pub(crate) fn first_sized_candidates_with_clusters(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    links: &[Option<super::ClusterLink>],
) -> Result<SizedCandidates, Error> {
    let mut optimizer = SizedOptimizer::new(graph, seed, order, links, false)?;
    optimizer.scorer.set_clusters(links);
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let node = optimizer.first_node(&mut work)?;
    optimizer.candidates(node, optimizer.state.phase.temperature, &mut work)
}

/// Edge lengths at the initial sized candidate positions, in search order.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SizedEdgeCosts {
    pub node: String,
    pub turn_cost: f64,
    pub edge_costs: Vec<Option<f64>>,
    pub symmetry: Vec<Option<f64>>,
}

/// Scores the accessible positions in the first sized candidate search.
///
/// # Errors
/// Returns an error if the component or its search exceeds the placement limits.
pub fn first_sized_edge_costs(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<SizedEdgeCosts, Error> {
    Ok(first_sized_evaluation(graph, seed, order)?.0)
}

/// Returns the location selected by the first sized move.
///
/// # Errors
/// Returns an error if the component or its search exceeds the placement limits.
pub fn first_sized_move(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<Point, Error> {
    let point = first_sized_evaluation(graph, seed, order)?.1;
    Ok(Point {
        x: point.x + 0.0,
        y: point.y + 0.0,
    })
}

fn first_sized_evaluation(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<(SizedEdgeCosts, Point), Error> {
    let mut optimizer = SizedOptimizer::new(graph, seed, order, &[], false)?;
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let node = optimizer.first_node(&mut work)?;
    let candidates = optimizer.candidates(node, optimizer.state.phase.temperature, &mut work)?;
    let mut evaluation = SizedEdgeCosts {
        node: candidates.node,
        turn_cost: optimizer.scorer.turn_cost(),
        edge_costs: Vec::with_capacity(candidates.points.len()),
        symmetry: Vec::with_capacity(candidates.points.len()),
    };
    let chosen = optimizer.choose_move(
        node,
        &candidates.points,
        false,
        &mut work,
        Some(&mut evaluation),
    )?;
    Ok((evaluation, chosen))
}

/// Returns the boxes after the first sized optimization pass, before compaction.
///
/// # Errors
/// Returns an error for unsupported component topology or exhausted placement work.
pub fn first_sized_pass(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<Vec<NodeGeometry>, Error> {
    let mut optimizer = SizedOptimizer::new(graph, seed, order, &[], false)?;
    optimizer.pass(optimizer.state.phase.temperature)?;
    Ok(optimizer.state.nodes)
}

/// Runs the first sized pass for an ordinary local compound scope.
/// # Errors
/// Rejects invalid proximity indices and unsupported placement inputs.
pub fn first_sized_pass_with_proximity(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    nears: &[Vec<usize>],
    herds: &[Option<HerdSide>],
) -> Result<Vec<NodeGeometry>, Error> {
    let mut optimizer = SizedOptimizer::new_with_proximity(graph, seed, order, nears, herds)?;
    optimizer.pass(optimizer.state.phase.temperature)?;
    Ok(optimizer.state.nodes)
}

struct SizedOptimizer {
    source_spacing: Vec<crate::layout_graph::source_views::SourceNodeSpacing>,
    source_long_distance: Vec<Vec<(usize, [i64; 2])>>,
    state: Transition,
    adjacency: Vec<Vec<super::Neighbor>>,
    scorer: EdgeCost,
    cell: f64,
    abductions: Vec<FrameAbduction>,
    frame_ids: Vec<i64>,
    checked_offsets: Option<checked_offsets::CheckedOffsets>,
    placement_limits: Vec<GridPlacementLimit>,
    fixed_origin: Option<Point>,
    source_idle: Option<bool>,
    ancestor_obstacles: Vec<Box>,
}

fn vessel_arrangements(
    size: usize,
    links: &[Option<super::ClusterLink>],
) -> Result<Vec<Option<crate::layout_graph::Arrangement>>, Error> {
    if links.is_empty() {
        return Ok(Vec::new());
    }
    let mut arrangements = vec![None; size];
    for link in links.iter().flatten() {
        let arrangement = arrangements
            .get_mut(link.vessel)
            .ok_or(Error::InvalidGraph)?;
        *arrangement = Some(link.arrangement);
    }
    Ok(arrangements)
}

impl SizedOptimizer {
    fn new(
        graph: &Graph,
        seed: i64,
        order: PlacementOrder<'_>,
        clusters: &[Option<super::ClusterLink>],
        separate_loop_corners: bool,
    ) -> Result<Self, Error> {
        let ranks = order_ranks(graph.nodes.len(), order.entities)?;
        let vessels = vessel_arrangements(graph.nodes.len(), clusters)?;
        let state = prepare_transition(
            graph,
            seed,
            ranks,
            &[],
            &[],
            &vessels,
            separate_loop_corners,
        )?;
        Self::from_transition(graph, state, order.obstacles)
    }

    fn new_with_proximity(
        graph: &Graph,
        seed: i64,
        order: PlacementOrder<'_>,
        nears: &[Vec<usize>],
        herds: &[Option<HerdSide>],
    ) -> Result<Self, Error> {
        Self::new_with_scope_proximity(graph, seed, order, nears, herds, Vec::new(), &[])
    }

    fn new_with_scope_proximity(
        graph: &Graph,
        seed: i64,
        order: PlacementOrder<'_>,
        nears: &[Vec<usize>],
        herds: &[Option<HerdSide>],
        common_uncles: Vec<Vec<usize>>,
        clusters: &[Option<super::ClusterLink>],
    ) -> Result<Self, Error> {
        let ranks = order_ranks(graph.nodes.len(), order.entities)?;
        let nears = ordered_nears(nears, &ranks)?;
        let herds = if herds.len() == graph.nodes.len() {
            herds.to_vec()
        } else {
            return Err(Error::InvalidGraph);
        };
        let vessels = vessel_arrangements(graph.nodes.len(), clusters)?;
        let state =
            prepare_transition(graph, seed, ranks, &nears, &common_uncles, &vessels, false)?;
        let mut optimizer = Self::from_transition(graph, state, order.obstacles)?;
        optimizer.scorer.set_common_uncles(common_uncles);
        optimizer
            .scorer
            .set_proximity(nears, herds, &optimizer.state.nodes);
        Ok(optimizer)
    }

    fn from_transition(
        graph: &Graph,
        state: Transition,
        obstacles: &[usize],
    ) -> Result<Self, Error> {
        let cell = state.phase.grid.cell_size;
        let adjacency = placement_adjacency(graph)?;
        let scorer = EdgeCost::new(graph, &state.nodes, cell, obstacles)?;
        Ok(Self {
            state,
            adjacency,
            scorer,
            cell,
            abductions: Vec::new(),
            frame_ids: Vec::new(),
            checked_offsets: None,
            placement_limits: Vec::new(),
            source_spacing: Vec::new(),
            source_long_distance: Vec::new(),
            fixed_origin: None,
            source_idle: None,
            ancestor_obstacles: Vec::new(),
        })
    }

    fn first_node(&mut self, work: &mut Work) -> Result<usize, Error> {
        self.shuffled_indices(work)?
            .into_iter()
            .find(|&node| self.movable(node))
            .ok_or(Error::UnsupportedGraph)
    }

    fn movable(&self, node: usize) -> bool {
        let body = &self.state.nodes[node];
        body.width <= MAX_MOVABLE_CELLS * self.cell
            && body.height <= MAX_MOVABLE_CELLS * self.cell
            && self.source_movable(node)
            && (!self.adjacency[node].is_empty() || !self.scorer.nears(node).is_empty())
    }

    fn source_movable(&self, node: usize) -> bool {
        self.placement_limits
            .get(node)
            .is_none_or(|limit| limit.fixed.is_none() && !limit.in_tree)
    }

    fn origin_of(&self, anchor: usize) -> Option<Point> {
        let fixed = self.placement_limits.get(anchor)?.fixed?;
        let position = self.position(anchor);
        Some(Point {
            x: position.x - fixed.x,
            y: position.y - fixed.y,
        })
    }

    fn shuffled_indices(&mut self, work: &mut Work) -> Result<Vec<usize>, Error> {
        let mut indices = (0..self.state.nodes.len()).collect::<Vec<_>>();
        work.add(indices.len())?;
        self.state.phase.rng.shuffle(&mut indices, || work.add(1))?;
        Ok(indices)
    }

    fn candidates(
        &mut self,
        node: usize,
        temperature: f64,
        work: &mut Work,
    ) -> Result<SizedCandidates, Error> {
        let body = &self.state.nodes[node];
        let origin = self
            .placement_limits
            .get(node)
            .and_then(|limit| self.origin_of(limit.anchor?));
        let mut neighbors = self.adjacency[node]
            .iter()
            .map(|edge| edge.node)
            .collect::<Vec<_>>();
        if neighbors.is_empty() {
            neighbors.extend_from_slice(self.scorer.nears(node));
        }
        let (median, minimizing_self) = if let Some((neighbors, protruding)) =
            self.scorer.optimization_neighbors(&self.state.nodes, node)
        {
            work.add(neighbors.len())?;
            let neighbors = median_of_member_boxes(neighbors);
            let minimizing_self = protruding.is_empty();
            // A vessel's candidate aligns its authored endpoints with the
            // adjacent median rather than aligning the vessel origin itself.
            let adjustment = if minimizing_self {
                Point { x: 0.0, y: 0.0 }
            } else {
                let center = median_of_member_boxes(protruding);
                Point {
                    x: center.x / self.cell - body.x / self.cell,
                    y: center.y / self.cell - body.y / self.cell,
                }
            };
            let mut coordinate = |center: f64, extent: f64, adjustment: f64, floor: Option<f64>| {
                let perturbed = perturb_sized_coordinate(
                    center / self.cell,
                    extent / self.cell,
                    temperature,
                    floor,
                    &mut self.state.phase.rng,
                );
                round_sized_coordinate(perturbed - adjustment, floor, self.cell)
            };
            let median = Point {
                x: coordinate(
                    neighbors.x,
                    body.width,
                    adjustment.x,
                    origin.map(|point| point.x / self.cell),
                ),
                y: coordinate(
                    neighbors.y,
                    body.height,
                    adjustment.y,
                    origin.map(|point| point.y / self.cell),
                ),
            };
            (median, minimizing_self)
        } else if self.abductions.is_empty() {
            let median = if let [neighbor] = neighbors.as_slice() {
                let peer = &self.state.nodes[*neighbor];
                let center = super::optimizer_median::optimizer_singleton_median(
                    Some(Point {
                        x: peer.x,
                        y: peer.y,
                    }),
                    Some(super::optimizer_median::SizedNeighbor {
                        width: peer.width,
                        height: peer.height,
                        cell: self.cell,
                    }),
                    &mut work.0,
                )
                .map_err(super::optimizer_median::MedianError::into_layout_error)?;
                let mut coordinate = |center, extent: f64, floor| {
                    let perturbed = perturb_sized_coordinate(
                        center,
                        extent / self.cell,
                        temperature,
                        floor,
                        &mut self.state.phase.rng,
                    );
                    round_sized_coordinate(perturbed, floor, self.cell)
                };
                Point {
                    x: coordinate(
                        center.x,
                        body.width,
                        origin.map(|point| point.x / self.cell),
                    ),
                    y: coordinate(
                        center.y,
                        body.height,
                        origin.map(|point| point.y / self.cell),
                    ),
                }
            } else {
                work.add(neighbors.len())?;
                neighbor_median(
                    body,
                    &self.state.nodes,
                    &mut neighbors,
                    self.cell,
                    temperature,
                    &mut self.state.phase.rng,
                    origin,
                )
            };
            (median, true)
        } else {
            work.add(neighbors.len())?;
            let mut frame = frames::FrameMedian::new(self, node, &neighbors);
            let median = frame.jittered(
                body,
                self.cell,
                temperature,
                &mut self.state.phase.rng,
                origin,
            );
            (median, frame.minimizing_self())
        };
        let search = CandidateSearch {
            bodies: &self.state.nodes,
            index: node,
            cell: self.cell,
            gaps: &self.state.gaps[node],
            source_spacing: &self.source_spacing,
            minimizing_self,
            fixed_origin: self.fixed_origin,
        };
        let distance = search.nearest_distance(median, self.checked_offsets.as_mut(), work)?;
        let mut points = search.placement_points(
            median,
            distance,
            &self.state.ranks,
            self.source_long_distance.get(node).map(Vec::as_slice),
            work,
        )?;
        if self.scorer.has_herd(node) {
            if points.len() >= MAX_PLACEMENT_CANDIDATES {
                return Err(Error::WorkLimit);
            }
            points.push(self.position(node));
        }
        self.state.phase.rng.shuffle(&mut points, || work.add(1))?;
        Ok(SizedCandidates {
            node: body.id.clone(),
            median,
            distance,
            points,
        })
    }

    fn choose_move(
        &mut self,
        node: usize,
        candidates: &[Point],
        must_improve: bool,
        work: &mut Work,
        trace: Option<&mut SizedEdgeCosts>,
    ) -> Result<Point, Error> {
        self.choose_move_with_checks(node, candidates, must_improve, work, trace, None)
    }

    fn choose_move_with_checks(
        &mut self,
        node: usize,
        candidates: &[Point],
        must_improve: bool,
        work: &mut Work,
        mut trace: Option<&mut SizedEdgeCosts>,
        check: Option<&dyn Fn() -> Result<(), Error>>,
    ) -> Result<Point, Error> {
        let original = self.position(node);
        let mut scorer = self.scorer.sweep_scorer(node);
        let symmetry_cost = self.scorer.symmetry_cost(node);
        let mut best_score = if must_improve {
            let edge = scorer.score(&self.state.nodes, work, check)?;
            let columns = self
                .scorer
                .table_column_crossing(node, &self.state.nodes, Cancellation::None)
                .map_err(crate::Error::from_cancellation)?;
            let symmetry = self.scorer.symmetry(node, &self.state.nodes, work)?;
            (edge + columns) - symmetry * symmetry_cost
        } else {
            f64::INFINITY
        };
        let mut chosen = original;
        for &point in candidates {
            let search = CandidateSearch {
                bodies: &self.state.nodes,
                index: node,
                cell: self.cell,
                gaps: &self.state.gaps[node],
                source_spacing: &self.source_spacing,
                minimizing_self: true,
                fixed_origin: self.fixed_origin,
            };
            if point != original && search.occupied(point, work)? {
                if let Some(trace) = &mut trace {
                    trace.edge_costs.push(None);
                    trace.symmetry.push(None);
                }
                continue;
            }
            let trial = CandidatePosition::new(&mut self.state.nodes, node, point);
            let bound = ScoreBound::new(symmetry_cost, best_score);
            let edge = if trace.is_some() || point == original {
                scorer.score(trial.bodies, work, check)?
            } else {
                scorer.score_unless_above(trial.bodies, work, check, bound)?
            };
            let discarded = bound.discards(edge);
            if discarded && trace.is_none() {
                continue;
            }
            let columns = self
                .scorer
                .table_column_crossing(node, trial.bodies, Cancellation::None)
                .map_err(crate::Error::from_cancellation)?;
            let symmetry = self.scorer.symmetry(node, trial.bodies, work)?;
            if let Some(trace) = &mut trace {
                trace.edge_costs.push(Some(edge));
                trace.symmetry.push(Some(symmetry));
            }
            if discarded {
                continue;
            }
            let mut score = (edge + columns) - symmetry * symmetry_cost;
            let body = &trial.bodies[node];
            for obstacle in &self.ancestor_obstacles {
                work.add(1)?;
                if obstacle.x == -CONTAINER_PADDING && obstacle.y == -CONTAINER_PADDING {
                    continue;
                }
                if body.x < obstacle.right()
                    && body.x + body.width > obstacle.x
                    && body.y < obstacle.bottom()
                    && body.y + body.height > obstacle.y
                {
                    score += 3.0 * self.scorer.observe_turn_cost();
                }
            }
            let comparison = super::precision_compare(score, best_score);
            if comparison.is_lt() || comparison.is_eq() && point == original {
                best_score = score;
                chosen = point;
            }
        }
        if best_score.is_finite() {
            Ok(chosen)
        } else {
            Err(Error::WorkLimit)
        }
    }

    fn candidate_score(&self, node: usize, work: &mut Work) -> Result<(f64, f64), Error> {
        let edge = self.scorer.score(node, &self.state.nodes, work)?;
        let columns = self
            .scorer
            .table_column_crossing(node, &self.state.nodes, Cancellation::None)
            .map_err(crate::Error::from_cancellation)?;
        Ok((
            edge + columns,
            self.scorer.symmetry(node, &self.state.nodes, work)?,
        ))
    }

    fn move_score(&self, node: usize, work: &mut Work) -> Result<f64, Error> {
        let (edge, symmetry) = self.candidate_score(node, work)?;
        Ok(edge - symmetry * self.scorer.symmetry_cost(node))
    }

    fn position(&self, node: usize) -> Point {
        let body = &self.state.nodes[node];
        Point {
            x: body.x,
            y: body.y,
        }
    }

    fn move_to(&mut self, node: usize, point: Point) {
        move_body(&mut self.state.nodes[node], point);
    }

    fn pass(&mut self, temperature: f64) -> Result<bool, Error> {
        self.pass_with_fences(temperature, &mut |optimizer| {
            optimizer.scorer.sync_herd_fences(&optimizer.state.nodes);
            Ok(())
        })
    }

    fn pass_with_fences(
        &mut self,
        temperature: f64,
        sync_fences: &mut impl FnMut(&mut Self) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let mut work = Work::new(MAX_OPTIMIZATION_WORK);
        let order = self.shuffled_indices(&mut work)?;
        let mut changed = false;
        for node in order {
            if !self.movable(node) {
                continue;
            }
            if let Some(offsets) = &mut self.checked_offsets {
                offsets.clear();
            }
            let candidates = self.candidates(node, temperature, &mut work)?;
            let point = self.choose_move(
                node,
                &candidates.points,
                temperature == 0.0,
                &mut work,
                None,
            )?;
            if point != self.position(node) {
                changed = true;
                self.move_to(node, point);
                sync_fences(self)?;
            } else if let Some(other) = self.best_swap(node, &mut work)? {
                changed = true;
                self.swap(node, other);
                sync_fences(self)?;
            } else if self.transpose(node, &mut work)? {
                changed = true;
            } else if temperature != 0.0 {
                self.reconsider_hub(node, temperature, &mut work)?;
            }
        }
        Ok(changed)
    }

    fn reconsider_hub(
        &mut self,
        node: usize,
        temperature: f64,
        work: &mut Work,
    ) -> Result<(), Error> {
        let neighbors = &self.adjacency[node];
        let spokes = neighbors
            .iter()
            .filter_map(|edge| (self.adjacency[edge.node].len() == 1).then_some(edge.node))
            .collect::<Vec<_>>();
        if spokes.is_empty() || spokes.len() == neighbors.len() {
            return Ok(());
        }
        let chosen = self.with_spokes_suppressed(node, &spokes, |optimizer| {
            let candidates = optimizer.candidates(node, temperature, work)?;
            optimizer.choose_move(node, &candidates.points, false, work, None)
        })?;
        self.move_to(node, chosen);
        // The upstream pass reports the first move, swap and transpose only.
        Ok(())
    }

    fn with_spokes_suppressed<T>(
        &mut self,
        node: usize,
        spokes: &[usize],
        search: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let original_neighbors = std::mem::take(&mut self.adjacency[node]);
        self.adjacency[node].extend(
            original_neighbors
                .iter()
                .copied()
                .filter(|edge| !spokes.contains(&edge.node)),
        );
        let original_edges = self.scorer.suppress_spokes(node, spokes);
        let original_gaps = self.state.gaps[node].clone();
        for &spoke in spokes {
            self.state.gaps[node][spoke].edge_count = 0;
        }
        let result = search(self);
        self.state.gaps[node] = original_gaps;
        self.adjacency[node] = original_neighbors;
        self.scorer.restore_incident_edges(node, original_edges);
        result
    }
}

fn move_body(body: &mut NodeGeometry, point: Point) {
    // Go applies a movement delta, canonicalizing rounded negative zero.
    body.x = point.x + 0.0;
    body.y = point.y + 0.0;
}

struct CandidatePosition<'a> {
    bodies: &'a mut [NodeGeometry],
    node: usize,
    original: Point,
}

impl<'a> CandidatePosition<'a> {
    fn new(bodies: &'a mut [NodeGeometry], node: usize, candidate: Point) -> Self {
        let body = &mut bodies[node];
        let original = Point {
            x: body.x,
            y: body.y,
        };
        move_body(body, candidate);
        Self {
            bodies,
            node,
            original,
        }
    }
}

impl Drop for CandidatePosition<'_> {
    fn drop(&mut self) {
        let body = &mut self.bodies[self.node];
        (body.x, body.y) = (self.original.x, self.original.y);
    }
}

fn neighbor_median(
    body: &NodeGeometry,
    nodes: &[NodeGeometry],
    indices: &mut [usize],
    cell: f64,
    temperature: f64,
    rng: &mut GoRand,
    origin: Option<Point>,
) -> Point {
    let median = |indices: &mut [usize],
                  size: f64,
                  projection: fn(&NodeGeometry) -> (f64, f64),
                  floor: Option<f64>| {
        indices.sort_unstable_by(|&a, &b| {
            let (a_start, a_width) = projection(&nodes[a]);
            let (b_start, b_width) = projection(&nodes[b]);
            (a_start + a_width / 2.0)
                .total_cmp(&(b_start + b_width / 2.0))
                .then(a.cmp(&b))
        });
        let middle = indices.len() / 2;
        let (start, width) = projection(&nodes[indices[middle]]);
        let mut median = start + width / 2.0;
        if indices.len().is_multiple_of(2) {
            let (start, width) = projection(&nodes[indices[middle - 1]]);
            median = (median + start + width / 2.0) / 2.0;
        }
        let perturbed =
            perturb_sized_coordinate(median / cell, size / cell, temperature, floor, rng);
        round_sized_coordinate(perturbed, floor, cell)
    };
    let mut median = median;
    Point {
        x: median(
            indices,
            body.width,
            |body| (body.x, body.width),
            origin.map(|point| point.x / cell),
        ),
        y: median(
            indices,
            body.height,
            |body| (body.y, body.height),
            origin.map(|point| point.y / cell),
        ),
    }
}

fn perturb_sized_coordinate(
    median: f64,
    extent: f64,
    temperature: f64,
    floor: Option<f64>,
    rng: &mut GoRand,
) -> f64 {
    let start = floor
        .filter(|&floor| median < floor)
        .map_or(median, |floor| floor + temperature * extent);
    start + (-temperature * extent + rng.float64() * (2.0 * temperature * extent))
}

fn round_sized_coordinate(median: f64, floor: Option<f64>, cell: f64) -> f64 {
    (floor.map_or(median, |floor| median.max(floor)) * cell).round()
}

fn median_of_member_boxes(mut nodes: Vec<NodeGeometry>) -> Point {
    let mut coordinate = |project: fn(&NodeGeometry) -> (f64, f64)| {
        let center = |node: &NodeGeometry| {
            let (start, extent) = project(node);
            start + extent / 2.0
        };
        nodes.sort_unstable_by(|first, second| {
            center(first).total_cmp(&center(second)).then_with(|| {
                first
                    .id
                    .parse::<i64>()
                    .ok()
                    .cmp(&second.id.parse::<i64>().ok())
            })
        });
        let middle = nodes.len() / 2;
        let high = center(&nodes[middle]);
        if nodes.len().is_multiple_of(2) {
            let (start, extent) = project(&nodes[middle - 1]);
            (high + start + extent / 2.0) / 2.0
        } else {
            high
        }
    };
    Point {
        x: coordinate(|node| (node.x, node.width)),
        y: coordinate(|node| (node.y, node.height)),
    }
}

struct CandidateSearch<'a> {
    bodies: &'a [NodeGeometry],
    index: usize,
    cell: f64,
    gaps: &'a [Spacing],
    source_spacing: &'a [crate::layout_graph::source_views::SourceNodeSpacing],
    minimizing_self: bool,
    fixed_origin: Option<Point>,
}

impl CandidateSearch<'_> {
    fn nearest_distance(
        &self,
        median: Point,
        mut checked: Option<&mut checked_offsets::CheckedOffsets>,
        work: &mut Work,
    ) -> Result<i32, Error> {
        for distance in 0..=MAX_SEARCH_DISTANCE {
            for x in (-distance..=distance).rev() {
                let y = distance - x.abs();
                if y != 0
                    && self.ring_point_unoccupied(median, x, -y, checked.as_deref_mut(), work)?
                {
                    return Ok(distance);
                }
                if self.ring_point_unoccupied(median, x, y, checked.as_deref_mut(), work)? {
                    return Ok(distance);
                }
            }
        }
        Err(Error::WorkLimit)
    }

    fn ring_point_unoccupied(
        &self,
        median: Point,
        x: i32,
        y: i32,
        mut checked: Option<&mut checked_offsets::CheckedOffsets>,
        work: &mut Work,
    ) -> Result<bool, Error> {
        self.around(x, y, |offset| {
            if let Some(offsets) = &mut checked {
                work.add(1)?;
                if !offsets.register(offset)? {
                    return Ok(false);
                }
            }
            let point = self.rounded(median, offset);
            self.occupied(point, work).map(|occupied| !occupied)
        })
    }

    fn occupied(&self, point: Point, work: &mut Work) -> Result<bool, Error> {
        if !self.allows(point) {
            return Ok(true);
        }
        work.add(self.bodies.len())?;
        if self
            .bodies
            .iter()
            .any(|body| body.x == point.x && body.y == point.y)
        {
            return Ok(true);
        }
        self.overlaps(point, None, work)
    }

    fn allows(&self, point: Point) -> bool {
        self.fixed_origin
            .is_none_or(|origin| point.x >= origin.x && point.y >= origin.y)
    }

    fn overlaps(
        &self,
        point: Point,
        exception: Option<usize>,
        work: &mut Work,
    ) -> Result<bool, Error> {
        work.add(self.bodies.len())?;
        let own = &self.bodies[self.index];
        for (index, other) in self.bodies.iter().enumerate() {
            if index == self.index
                || exception == Some(index)
                || !within_overlap_prefilter(own, point, other)
            {
                continue;
            }
            let source = self
                .source_spacing
                .get(self.index)
                .map(|&first| [first, self.source_spacing[index]]);
            if overlaps_at_with_source(own, other, point, self.gaps[index], source) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn placement_points(
        &self,
        median: Point,
        distance: i32,
        entity_ranks: &[usize],
        source_long_distance: Option<&[(usize, [i64; 2])]>,
        work: &mut Work,
    ) -> Result<Vec<Point>, Error> {
        let radius = distance + 1;
        let mut seen = HashSet::new();
        let mut points = Vec::new();
        let mut add = |offset, work: &mut Work| {
            work.add(1)?;
            let point = self.rounded(median, offset);
            if !self.allows(point) {
                return Ok(false);
            }
            let key = (coordinate_bits(point.x), coordinate_bits(point.y));
            if seen.insert(key) {
                if points.len() == MAX_PLACEMENT_CANDIDATES {
                    return Err(Error::WorkLimit);
                }
                points.push(point);
            }
            Ok(false)
        };
        for x in (-radius..=radius).rev() {
            for y in 0..=radius - x.abs() {
                if y != 0 {
                    self.around(x, -y, |offset| add(offset, work))?;
                }
                self.around(x, y, |offset| add(offset, work))?;
            }
        }
        let mut neighbors = Vec::new();
        if let Some(requirements) = source_long_distance {
            if !requirements.is_empty() {
                for &(node, minimum) in requirements {
                    work.add(1)?;
                    neighbors.push((node, minimum.map(|extent| extent as f64)));
                }
                work.0
                    .add_sort(i64::try_from(neighbors.len()).map_err(|_| Error::WorkLimit)?)
                    .map_err(crate::limits::OptimizationError::into_layout_error)?;
            }
        } else if self.gaps.iter().any(|spacing| {
            spacing.edge_count >= 3 && spacing.minimum.iter().any(|&size| size > self.cell)
        }) {
            neighbors.extend(self.gaps.iter().enumerate().filter_map(|(index, spacing)| {
                spacing
                    .minimum
                    .iter()
                    .any(|&size| size > self.cell)
                    .then_some((index, spacing.minimum))
            }));
        }
        neighbors.sort_unstable_by_key(|(index, _)| entity_ranks[*index]);
        let own = &self.bodies[self.index];
        for (index, [width, height]) in neighbors {
            if source_long_distance.is_some() {
                work.add(1)?;
            }
            let neighbor = &self.bodies[index];
            let x = neighbor.x - median.x;
            let y = neighbor.y - median.y;
            let cell = self.cell;
            if width > cell {
                add(
                    Point {
                        x: ((x - own.width - width) / cell).floor() * cell,
                        y,
                    },
                    work,
                )?;
                add(
                    Point {
                        x: ((x + neighbor.width + width) / cell).ceil() * cell,
                        y,
                    },
                    work,
                )?;
            }
            if height > cell {
                add(
                    Point {
                        x,
                        y: ((y - own.height - height) / cell).floor() * cell,
                    },
                    work,
                )?;
                add(
                    Point {
                        x,
                        y: ((y + neighbor.height + height) / cell).ceil() * cell,
                    },
                    work,
                )?;
            }
        }
        Ok(points)
    }

    fn around(
        &self,
        x: i32,
        y: i32,
        mut test: impl FnMut(Point) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let body = &self.bodies[self.index];
        let x = f64::from(x) * self.cell;
        let y = f64::from(y) * self.cell;
        if test(Point { x, y })? {
            return Ok(true);
        }
        // Only moves minimizing the body's own position search its corners.
        if !self.minimizing_self {
            return Ok(false);
        }
        let mut at_x = x - body.width;
        while at_x <= x {
            let mut at_y = y - body.height;
            while at_y <= y {
                if (at_x != x || at_y != y) && test(Point { x: at_x, y: at_y })? {
                    return Ok(true);
                }
                at_y += self.cell;
            }
            at_x += self.cell;
        }
        Ok(false)
    }

    fn rounded(&self, median: Point, offset: Point) -> Point {
        Point {
            x: ((median.x + offset.x) / self.cell).round() * self.cell,
            y: ((median.y + offset.y) / self.cell).round() * self.cell,
        }
    }
}

fn coordinate_bits(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}
