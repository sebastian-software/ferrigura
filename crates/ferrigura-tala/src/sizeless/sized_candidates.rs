// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/{sized_optimizer,optimization_guard,types}.go.

use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use serde::{Deserialize, Serialize};

use super::optimizer_median::{
    MedianError, Mode, Neighbor as MedianNeighbor, median as optimizer_median,
};
use super::sized_cost::{EdgeCost, ScoreBound};
use super::transition::{Spacing, Transition, overlaps_at, prepare_transition};
use super::{
    MAX_OPTIMIZATION_WORK, MAX_SEARCH_DISTANCE, PlacementOrder, Work, capture_optimizer_bodies,
    order_ranks, ordered_nears, placement_adjacency,
};
use crate::go_rand::GoRand;
use crate::layout_graph::HerdSide;
use crate::limits::{Cancellation, WorkError};
use crate::{Error, Graph, NodeGeometry, Point};

mod adjustments;
mod compaction;
mod frames;
pub(crate) use self::frames::{ScopedCosts, optimize_scoped_bodies};
mod join;

pub use compaction::{
    SizedStep, first_sized_compaction, optimize_sized_phase, optimize_sized_with_proximity,
    sized_phase_snapshots,
};

pub(crate) use compaction::{
    optimize_sized_with_cluster_candidates, sized_phase_snapshots_with_clusters,
};
pub use frames::{
    FrameAbduction, FrameScoring, RelativeBody, first_sized_candidates_with_frames,
    first_sized_frame_edge_costs, optimize_sized_frames,
};

#[cfg(test)]
mod tests;

const MAX_PLACEMENT_CANDIDATES: usize = 1_000_000;
const MAX_MOVABLE_CELLS: f64 = 100.0;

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
    let mut optimizer = SizedOptimizer::new(graph, seed, order, links)?;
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
    let mut optimizer = SizedOptimizer::new(graph, seed, order, &[])?;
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
    let mut optimizer = SizedOptimizer::new(graph, seed, order, &[])?;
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
    state: Transition,
    adjacency: Vec<Vec<super::Neighbor>>,
    scorer: EdgeCost,
    cell: f64,
    abductions: Vec<FrameAbduction>,
    frame_ids: Vec<i64>,
    saved_bodies: Vec<[f64; 4]>,
}

fn vessel_arrangements(
    size: usize,
    links: &[Option<super::ClusterLink>],
) -> Result<Vec<Option<crate::layout_graph::leaf_clusters::Arrangement>>, Error> {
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
    ) -> Result<Self, Error> {
        let ranks = order_ranks(graph.nodes.len(), order.entities)?;
        let vessels = vessel_arrangements(graph.nodes.len(), clusters)?;
        let state = prepare_transition(graph, seed, ranks, &[], &[], &vessels)?;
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
        let state = prepare_transition(graph, seed, ranks, &nears, &common_uncles, &vessels)?;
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
            saved_bodies: Vec::new(),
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
            && (!self.adjacency[node].is_empty() || !self.scorer.nears(node).is_empty())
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
        let mut neighbors = self.adjacency[node]
            .iter()
            .map(|edge| edge.node)
            .collect::<Vec<_>>();
        if neighbors.is_empty() {
            neighbors.extend_from_slice(self.scorer.nears(node));
        }
        work.add(neighbors.len())?;
        let (median, minimizing_self) = if let Some((neighbors, protruding)) =
            self.scorer.optimization_neighbors(&self.state.nodes, node)
        {
            let center = median_of_member_boxes(&neighbors, self.cell, work)?;
            let center = jitter_median(
                body,
                center,
                self.cell,
                temperature,
                &mut self.state.phase.rng,
            );
            let minimizing_self = protruding.is_empty();
            // A vessel's candidate aligns its authored endpoints with the
            // adjacent median rather than aligning the vessel origin itself.
            let adjustment = if minimizing_self {
                Point { x: 0.0, y: 0.0 }
            } else {
                let interior = median_of_member_boxes(&protruding, self.cell, work)?;
                Point {
                    x: interior.x - body.x / self.cell,
                    y: interior.y - body.y / self.cell,
                }
            };
            let median = grid_position(
                Point {
                    x: center.x - adjustment.x,
                    y: center.y - adjustment.y,
                },
                self.cell,
            );
            (median, minimizing_self)
        } else if self.abductions.is_empty() {
            let center = neighbor_median(
                &self.state.nodes,
                &neighbors,
                &self.state.ranks,
                self.cell,
                work,
            )?;
            let center = jitter_median(
                body,
                center,
                self.cell,
                temperature,
                &mut self.state.phase.rng,
            );
            (grid_position(center, self.cell), true)
        } else {
            let frame = frames::FrameMedian::new(self, node, &neighbors);
            let median = frame.jittered(
                body,
                self.cell,
                temperature,
                &mut self.state.phase.rng,
                work,
            )?;
            (median, frame.minimizing_self())
        };
        let search = CandidateSearch {
            bodies: &self.state.nodes,
            index: node,
            cell: self.cell,
            gaps: &self.state.gaps[node],
            minimizing_self,
        };
        let distance = search.nearest_distance(median, work)?;
        let mut points = search.placement_points(median, distance, &self.state.ranks, work)?;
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
                .map_err(WorkError::into_layout_error)?;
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
                minimizing_self: true,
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
                .map_err(WorkError::into_layout_error)?;
            let symmetry = self.scorer.symmetry(node, trial.bodies, work)?;
            if let Some(trace) = &mut trace {
                trace.edge_costs.push(Some(edge));
                trace.symmetry.push(Some(symmetry));
            }
            if discarded {
                continue;
            }
            let score = (edge + columns) - symmetry * symmetry_cost;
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
            .map_err(WorkError::into_layout_error)?;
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
        self.pass_with_limit(temperature, Cancellation::None, MAX_OPTIMIZATION_WORK)
    }

    fn pass_with_limit(
        &mut self,
        temperature: f64,
        cancellation: Cancellation<'_>,
        limit: u64,
    ) -> Result<bool, Error> {
        let mut work = Work::start(cancellation, "LocalOptimize", limit)?;
        let mut snapshot = std::mem::take(&mut self.saved_bodies);
        let boxes = self
            .state
            .nodes
            .iter()
            .map(|node| [node.x, node.y, node.width, node.height]);
        if let Err(error) = capture_optimizer_bodies(boxes, &mut snapshot, &mut work) {
            snapshot.clear();
            self.saved_bodies = snapshot;
            return Err(error);
        }
        let score_state = self.scorer.pass_state();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let changed = self.pass_guarded(temperature, &mut work)?;
            work.finish()?;
            Ok(changed)
        }));
        if !matches!(result, Ok(Ok(_))) {
            for (node, &[x, y, width, height]) in self.state.nodes.iter_mut().zip(&snapshot) {
                (node.x, node.y, node.width, node.height) = (x, y, width, height);
            }
            self.scorer.restore_pass_state(score_state);
        }
        snapshot.clear();
        self.saved_bodies = snapshot;
        result.unwrap_or_else(|panic| resume_unwind(panic))
    }

    fn pass_guarded(&mut self, temperature: f64, work: &mut Work<'_>) -> Result<bool, Error> {
        let order = self.shuffled_indices(work)?;
        let mut changed = false;
        for node in order {
            if !self.movable(node) {
                continue;
            }
            let candidates = self.candidates(node, temperature, work)?;
            let point =
                self.choose_move(node, &candidates.points, temperature == 0.0, work, None)?;
            if point != self.position(node) {
                changed = true;
                self.move_to(node, point);
                self.scorer.sync_herd_fences(&self.state.nodes);
            } else if let Some(other) = self.best_swap(node, work)? {
                changed = true;
                self.swap(node, other);
                self.scorer.sync_herd_fences(&self.state.nodes);
            } else if self.transpose(node, work)? {
                changed = true;
            } else if temperature != 0.0 {
                self.reconsider_hub(node, temperature, work)?;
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
        let result = catch_unwind(AssertUnwindSafe(|| search(self)));
        self.state.gaps[node] = original_gaps;
        self.adjacency[node] = original_neighbors;
        self.scorer.restore_incident_edges(node, original_edges);
        result.unwrap_or_else(|panic| resume_unwind(panic))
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
    nodes: &[NodeGeometry],
    indices: &[usize],
    entity_ranks: &[usize],
    cell: f64,
    work: &mut Work,
) -> Result<Point, Error> {
    optimizer_median(
        indices.iter().map(|&index| {
            let id = i64::try_from(entity_ranks[index]).expect("bounded placement entity rank");
            nodes
                .get(index)
                .map(|body| MedianNeighbor::positioned(id, body))
        }),
        Mode::Sized(cell),
        &mut work.0,
    )
    .map_err(MedianError::into_layout_error)
}

fn median_of_member_boxes(
    nodes: &[NodeGeometry],
    cell: f64,
    work: &mut Work,
) -> Result<Point, Error> {
    optimizer_median(
        nodes.iter().map(|body| {
            Some(MedianNeighbor::positioned(
                body.id.parse().unwrap_or_default(),
                body,
            ))
        }),
        Mode::Sized(cell),
        &mut work.0,
    )
    .map_err(MedianError::into_layout_error)
}

fn jitter_median(
    body: &NodeGeometry,
    median: Point,
    cell: f64,
    temperature: f64,
    rng: &mut GoRand,
) -> Point {
    let mut coordinate = |center: f64, size: f64| {
        let extent = size / cell;
        let jitter = -temperature * extent + rng.float64() * (2.0 * temperature * extent);
        center + jitter
    };
    Point {
        x: coordinate(median.x, body.width),
        y: coordinate(median.y, body.height),
    }
}

fn grid_position(median: Point, cell: f64) -> Point {
    Point {
        x: (median.x * cell).round(),
        y: (median.y * cell).round(),
    }
}

struct CandidateSearch<'a> {
    bodies: &'a [NodeGeometry],
    index: usize,
    cell: f64,
    gaps: &'a [Spacing],
    minimizing_self: bool,
}

impl CandidateSearch<'_> {
    fn nearest_distance(&self, median: Point, work: &mut Work) -> Result<i32, Error> {
        for distance in 0..=MAX_SEARCH_DISTANCE {
            for x in (-distance..=distance).rev() {
                let y = distance - x.abs();
                if y != 0 && self.ring_point_unoccupied(median, x, -y, work)? {
                    return Ok(distance);
                }
                if self.ring_point_unoccupied(median, x, y, work)? {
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
        work: &mut Work,
    ) -> Result<bool, Error> {
        self.around(x, y, |offset| {
            let point = self.rounded(median, offset);
            self.occupied(point, work).map(|occupied| !occupied)
        })
    }

    fn occupied(&self, point: Point, work: &mut Work) -> Result<bool, Error> {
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

    fn overlaps(
        &self,
        point: Point,
        exception: Option<usize>,
        work: &mut Work,
    ) -> Result<bool, Error> {
        work.add(self.bodies.len())?;
        let own = &self.bodies[self.index];
        let right = point.x + own.width;
        let bottom = point.y + own.height;
        for (index, other) in self.bodies.iter().enumerate() {
            if index == self.index || exception == Some(index) {
                continue;
            }
            let other_right = other.x + other.width;
            let other_bottom = other.y + other.height;
            if point.x > other_right + 500.0
                || right + 500.0 < other.x
                || point.y > other_bottom + 500.0
                || bottom + 500.0 < other.y
            {
                continue;
            }
            if overlaps_at(own, other, point, self.gaps[index]) {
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
        work: &mut Work,
    ) -> Result<Vec<Point>, Error> {
        let radius = distance + 1;
        let mut seen = HashSet::new();
        let mut points = Vec::new();
        let mut add = |offset| {
            work.add(1)?;
            let point = self.rounded(median, offset);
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
                    self.around(x, -y, &mut add)?;
                }
                self.around(x, y, &mut add)?;
            }
        }
        if self.gaps.iter().any(|spacing| {
            spacing.edge_count >= 3 && spacing.minimum.iter().any(|&size| size > self.cell)
        }) {
            let own = &self.bodies[self.index];
            let mut neighbors: Vec<_> = self
                .gaps
                .iter()
                .enumerate()
                .filter(|(_, spacing)| spacing.minimum.iter().any(|&size| size > self.cell))
                .collect();
            neighbors.sort_unstable_by_key(|(index, _)| entity_ranks[*index]);
            for (index, spacing) in neighbors {
                let neighbor = &self.bodies[index];
                let [width, height] = spacing.minimum;
                let x = neighbor.x - median.x;
                let y = neighbor.y - median.y;
                let cell = self.cell;
                if width > cell {
                    add(Point {
                        x: ((x - own.width - width) / cell).floor() * cell,
                        y,
                    })?;
                    add(Point {
                        x: ((x + neighbor.width + width) / cell).ceil() * cell,
                        y,
                    })?;
                }
                if height > cell {
                    add(Point {
                        x,
                        y: ((y - own.height - height) / cell).floor() * cell,
                    })?;
                    add(Point {
                        x,
                        y: ((y + neighbor.height + height) / cell).ceil() * cell,
                    })?;
                }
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
