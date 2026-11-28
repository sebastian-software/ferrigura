// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde:
// internal/placement/{node_placement,optimization_guard,sizeless_optimizer}.go
// and internal/placementcost/{edge_length,geometry}.go.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use crate::go_rand::GoRand;
use crate::initialize::{
    Cell, Grid, GridDirection, GridDirections, Neighbor, edge_cost, initialize_for_seed,
    near_distance, placement_adjacency, preferred_direction,
};
use crate::layout_graph::leaf_clusters::Arrangement;
use crate::{Error, Graph};

mod compaction;
pub(crate) mod dejitter;
mod direct;
pub(crate) mod measured;
mod optimizer_median;
mod refinement;
mod sized_candidates;
mod sized_cost;
mod transition;

pub(crate) use self::direct::{direct_flat_component_for_trial, directed_mirror_axes};
pub(crate) use self::refinement::{
    CompoundGroups, CompoundProximity, CompoundSwapCheckpoint, optimize_local_clusters,
    refine_compound,
};
pub(crate) use self::sized_candidates::{ScopedCosts, optimize_scoped_bodies};
pub(crate) use self::transition::clear_rotated_scope;

#[derive(Clone, Copy)]
pub(crate) struct HerdFence {
    pub side: crate::layout_graph::HerdSide,
    pub coordinate: f64,
}

pub use crate::placement::{combine_flat_components, repack_flat_components, repack_flat_routes};

pub(crate) use self::dejitter::dejitter_compound_routes_in_order;

pub use self::{
    dejitter::{
        dejitter as dejitter_flat_routes, dejitter_compound_routes,
        dejitter_compound_routes_with_clusters,
    },
    direct::{direct_flat_component, place_flat_component, place_flat_subgraph},
    measured::{
        first_sized_pass_from_measurements, flat_placement_from_measurements,
        refined_flat_from_measurements, refined_split_flat_from_measurements,
        sized_phase_from_measurements, sized_transition_from_measurements,
    },
    refinement::{RefinementSnapshot, refine_flat_component, refinement_snapshots},
    sized_candidates::{
        FrameAbduction, FrameScoring, RelativeBody, SizedCandidates, SizedStep,
        first_sized_candidates, first_sized_candidates_with_frames, first_sized_compaction,
        first_sized_edge_costs, first_sized_frame_edge_costs, first_sized_move, first_sized_pass,
        first_sized_pass_with_proximity, optimize_sized_frames, optimize_sized_phase,
        optimize_sized_with_proximity, sized_phase_snapshots,
    },
    sized_cost::FrameDescendant,
    transition::{transition_to_sized, transition_with_nears},
};
pub(crate) use refinement::Stage as RefinementStage;
pub(crate) use refinement::{
    ClusterMember, ClusterRefinement, RefinementTopology, refine_component,
};
pub(crate) use sized_candidates::{
    first_sized_candidates_with_clusters, optimize_sized_with_cluster_candidates,
    sized_phase_snapshots_with_clusters,
};
pub(crate) use sized_cost::clusters::ClusterLink;

/// Projects sibling and entity order into the prepared component's node indices.
#[derive(Clone, Copy)]
pub struct PlacementOrder<'a> {
    /// Authored sibling order used for obstacle scans.
    pub obstacles: &'a [usize],
    /// Ascending numeric D2 entity ID, used when geometry or degree ties.
    pub entities: &'a [usize],
}

const ITERATIONS_PER_SQRT_NODE: f64 = 90.0;
const COMPACTION_ITERATION: usize = 9;
const MAX_OPTIMIZATION_WORK: u64 = crate::limits::MAX_OPTIMIZATION_WORK_UNITS;
const MAX_SEARCH_DISTANCE: i32 = 100;
const PRECISION: f64 = 0.0001;

struct Work<'a>(crate::limits::OptimizationWorkGuard<'a>);

impl<'a> Work<'a> {
    const fn new(limit: u64) -> Self {
        Self(crate::limits::OptimizationWorkGuard::uncancellable(
            "OptimizePlacement",
            limit,
        ))
    }

    fn start(
        cancellation: crate::limits::Cancellation<'a>,
        location: &'static str,
        limit: u64,
    ) -> Result<Self, Error> {
        crate::limits::OptimizationWorkGuard::new(cancellation, location, limit)
            .map(Self)
            .map_err(Self::layout_error)
    }

    fn add(&mut self, count: usize) -> Result<(), Error> {
        let count = u64::try_from(count).map_err(|_| Error::WorkLimit)?;
        let result = if count == 1 {
            self.0.step()
        } else {
            self.0.add(count)
        };
        result.map_err(Self::layout_error)
    }

    fn finish(&self) -> Result<(), Error> {
        self.0.finish().map_err(Self::layout_error)
    }

    fn steps(&mut self, count: usize) -> Result<(), Error> {
        // A rejected scan retains all the units accepted before the refusal.
        for _ in 0..count {
            self.0.step().map_err(Self::layout_error)?;
        }
        Ok(())
    }

    const fn layout_error(error: crate::limits::OptimizationError) -> Error {
        match error.kind {
            crate::limits::OptimizationErrorKind::Cancelled(_) => Error::Cancelled,
            _ => Error::WorkLimit,
        }
    }
}

fn capture_optimizer_bodies<T>(
    bodies: impl IntoIterator<Item = T>,
    snapshot: &mut Vec<T>,
    work: &mut Work<'_>,
) -> Result<(), Error> {
    // The locally owned bodies precede the separate scan of herd assignments.
    work.finish()?;
    for body in bodies {
        work.add(1)?;
        snapshot.push(body);
    }
    for _ in &*snapshot {
        work.add(1)?;
    }
    Ok(())
}

/// Executes the seed-dependent first sizeless placement pass for an already
/// preprocessed flat placement component. The output precedes compaction.
///
/// # Errors
/// Returns an error for unsupported component topology or invalid measurements,
/// exhausted work, or a placement grid that lacks a candidate.
pub fn first_pass(graph: &Graph, seed: i64) -> Result<Grid, Error> {
    Ok(run(graph, seed, true, &[])?.grid)
}

/// Executes the entire sizeless phase including alternating-axis compaction.
///
/// # Errors
/// Returns an error for unsupported component topology or invalid measurements,
/// exhausted work, or a placement grid that lacks a candidate.
pub fn optimize_phase(graph: &Graph, seed: i64, entity_order: &[usize]) -> Result<Grid, Error> {
    let ranks = order_ranks(graph.nodes.len(), entity_order)?;
    Ok(run(graph, seed, false, &ranks)?.grid)
}

/// Executes a compound component's sizeless search with its local proximity constraints.
/// # Errors
/// Rejects invalid nearby-node indices, unsupported topology, or exhausted work.
pub fn phase_with_nears(
    graph: &Graph,
    seed: i64,
    first_pass_only: bool,
    entity_order: &[usize],
    nears: &[Vec<usize>],
) -> Result<Grid, Error> {
    let ranks = order_ranks(graph.nodes.len(), entity_order)?;
    let nears = ordered_nears(nears, &ranks)?;
    Ok(run_with_nears(graph, seed, first_pass_only, &ranks, &nears, &[], &[])?.grid)
}

fn ordered_nears(nears: &[Vec<usize>], ranks: &[usize]) -> Result<Vec<Vec<usize>>, Error> {
    if nears.is_empty() {
        return Ok(Vec::new());
    }
    if nears.len() != ranks.len()
        || nears.iter().enumerate().any(|(index, group)| {
            group
                .iter()
                .any(|&near| near >= ranks.len() || near == index)
        })
    {
        return Err(Error::InvalidGraph);
    }
    let mut ordered = nears.to_vec();
    for node in &mut ordered {
        node.sort_unstable_by_key(|&near| ranks[near]);
        node.dedup();
    }
    Ok(ordered)
}

pub(crate) fn order_ranks(node_count: usize, order: &[usize]) -> Result<Vec<usize>, Error> {
    if node_count > crate::MAX_NODES {
        return Err(Error::WorkLimit);
    }
    geometry_order_ranks(node_count, order)
}

fn geometry_order_ranks(node_count: usize, order: &[usize]) -> Result<Vec<usize>, Error> {
    if order.len() != node_count {
        return Err(Error::InvalidGraph);
    }
    let mut by_node = vec![usize::MAX; node_count];
    for (rank, &node) in order.iter().enumerate() {
        let current = by_node.get_mut(node).ok_or(Error::InvalidGraph)?;
        if std::mem::replace(current, rank) != usize::MAX {
            return Err(Error::InvalidGraph);
        }
    }
    Ok(by_node)
}

struct PhaseState {
    grid: Grid,
    rng: GoRand,
    temperature: f64,
    iterations: usize,
    cooling: f64,
    next_compaction: compaction::Axis,
}

fn run(
    graph: &Graph,
    seed: i64,
    first_pass_only: bool,
    ranks: &[usize],
) -> Result<PhaseState, Error> {
    run_with_nears(graph, seed, first_pass_only, ranks, &[], &[], &[])
}

struct GridCost<'a> {
    adjacency: &'a [Vec<Neighbor>],
    nears: &'a [Vec<usize>],
    common_uncles: &'a [Vec<usize>],
    measured: &'a [crate::Node],
    directions: GridDirections<'a>,
    penalize_direction: bool,
}

impl GridCost<'_> {
    fn nears(&self, node: usize) -> &[usize] {
        self.nears.get(node).map_or(&[], Vec::as_slice)
    }

    fn score(&self, positions: &[Cell], node: usize, work: &mut Work) -> Result<f64, Error> {
        self.prepare(node)
            .score_at(positions, positions[node], work)
    }

    fn prepare(&self, node: usize) -> GridNodeCost<'_> {
        GridNodeCost {
            node,
            links: &self.adjacency[node],
            nears: self.nears(node),
            common_uncles: self.common_uncles.get(node).map(Vec::as_slice),
            measured: self.measured,
            direction: self.directions.at(node),
            penalize_direction: self.penalize_direction,
        }
    }
}

struct GridNodeCost<'a> {
    node: usize,
    links: &'a [Neighbor],
    nears: &'a [usize],
    common_uncles: Option<&'a [usize]>,
    measured: &'a [crate::Node],
    direction: GridDirection,
    penalize_direction: bool,
}

impl GridNodeCost<'_> {
    fn optimizer_score(&self, positions: &[Cell], work: &mut Work) -> Result<f64, Error> {
        let degree = u64::try_from(self.links.len() + 1).map_err(|_| Error::WorkLimit)?;
        let size = u64::try_from(positions.len() + 1).map_err(|_| Error::WorkLimit)?;
        work.0
            .add_product(degree, size)
            .map_err(Work::layout_error)?;
        work.finish()?;
        // The node scorer uses its own work allowance after the optimizer charge.
        self.score_at(
            positions,
            positions[self.node],
            &mut Work::new(MAX_OPTIMIZATION_WORK),
        )
    }

    fn score_at(&self, positions: &[Cell], candidate: Cell, work: &mut Work) -> Result<f64, Error> {
        let at = |node| {
            if node == self.node {
                candidate
            } else {
                positions[node]
            }
        };
        work.add(self.links.len() + self.nears.len())?;
        let edges = self
            .links
            .iter()
            .map(|&edge| {
                edge_cost(
                    edge,
                    candidate,
                    at(edge.node),
                    self.direction,
                    self.penalize_direction,
                )
            })
            .sum::<f64>();
        let gap = self
            .nears
            .iter()
            .map(|&near| near_distance(candidate, at(near)))
            .reduce(f64::min)
            .unwrap_or(0.0);
        let mut total = edges + gap;
        if let Some(siblings) = self.common_uncles {
            total += sized_cost::uncle_penalty(
                siblings,
                1.0,
                |index| {
                    let node = &self.measured[index];
                    let (x, y) = at(index);
                    let origin = crate::Point {
                        x: f64::from(x),
                        y: f64::from(y),
                    };
                    (
                        sized_cost::Bounds::rectangle(origin, node.width, node.height),
                        [node.width, node.height],
                    )
                },
                work,
            )?;
        }
        Ok(total)
    }
}

fn run_with_nears(
    graph: &Graph,
    seed: i64,
    first_pass_only: bool,
    ranks: &[usize],
    nears: &[Vec<usize>],
    common_uncles: &[Vec<usize>],
    vessels: &[Option<Arrangement>],
) -> Result<PhaseState, Error> {
    let mut grid = initialize_for_seed(graph, nears, seed, vessels)?;
    let size = f64::from(u32::try_from(grid.nodes.len()).map_err(|_| Error::WorkLimit)?).sqrt();
    let mut temperature = 2.0 * size;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let iterations = (ITERATIONS_PER_SQRT_NODE * size) as usize;
    let passes = if first_pass_only { 1 } else { iterations / 2 };
    let iteration_count = u32::try_from(iterations).map_err(|_| Error::WorkLimit)?;
    let cooling = (0.2 / temperature).powf(1.0 / f64::from(iteration_count));
    let mut rng = GoRand::new(seed);
    let adjacency = placement_adjacency(graph)?;
    let cost = GridCost {
        adjacency: &adjacency,
        nears,
        common_uncles,
        measured: &graph.nodes,
        directions: GridDirections {
            authored: preferred_direction(graph)?,
            vessels,
        },
        penalize_direction: true,
    };
    let mut positions = grid
        .nodes
        .iter()
        .map(|node| (node.x, node.y))
        .collect::<Vec<_>>();
    let mut optimizer = SizelessOptimizer::new(cost, &positions);
    let mut axis = compaction::Axis::Horizontal;
    let idle = graph.edges.is_empty() && nears.iter().all(Vec::is_empty);
    for pass in 0..passes {
        if !idle {
            optimizer.pass(&mut positions, temperature, &mut rng)?;
        }
        if !first_pass_only && pass % COMPACTION_ITERATION == 0 {
            compaction::compact(&optimizer.cost, &mut positions, axis, ranks)?;
            optimizer.reset_occupied(&positions);
            axis = axis.opposite();
        }
        temperature *= cooling;
    }
    for (node, position) in grid.nodes.iter_mut().zip(positions) {
        (node.x, node.y) = position;
    }
    Ok(PhaseState {
        grid,
        rng,
        temperature,
        iterations,
        cooling,
        next_compaction: axis,
    })
}

struct SizelessOptimizer<'a> {
    cost: GridCost<'a>,
    occupied: HashMap<Cell, usize>,
    occupied_log: Vec<(Cell, Option<usize>)>,
    saved_positions: Vec<Cell>,
}

impl<'a> SizelessOptimizer<'a> {
    fn new(cost: GridCost<'a>, positions: &[Cell]) -> Self {
        Self {
            cost,
            occupied: positions
                .iter()
                .enumerate()
                .map(|(index, cell)| (*cell, index))
                .collect(),
            occupied_log: Vec::new(),
            saved_positions: Vec::new(),
        }
    }

    fn reset_occupied(&mut self, positions: &[Cell]) {
        self.occupied.clear();
        self.occupied.extend(
            positions
                .iter()
                .enumerate()
                .map(|(index, cell)| (*cell, index)),
        );
    }

    fn pass(
        &mut self,
        positions: &mut [Cell],
        temperature: f64,
        rng: &mut GoRand,
    ) -> Result<(), Error> {
        self.pass_with_limit(
            positions,
            temperature,
            rng,
            crate::limits::Cancellation::None,
            MAX_OPTIMIZATION_WORK,
        )
    }

    fn pass_with_limit(
        &mut self,
        positions: &mut [Cell],
        temperature: f64,
        rng: &mut GoRand,
        cancellation: crate::limits::Cancellation<'_>,
        limit: u64,
    ) -> Result<(), Error> {
        let mut work = Self::pass_work(cancellation, limit)?;
        self.pass_guarded(positions, temperature, rng, &mut work)
    }

    fn pass_work(
        cancellation: crate::limits::Cancellation<'_>,
        limit: u64,
    ) -> Result<Work<'_>, Error> {
        Work::start(cancellation, "sizelessOptimizer.optimize", limit)
    }

    fn pass_guarded(
        &mut self,
        positions: &mut [Cell],
        temperature: f64,
        rng: &mut GoRand,
        work: &mut Work<'_>,
    ) -> Result<(), Error> {
        let result =
            capture_optimizer_bodies(positions.iter().copied(), &mut self.saved_positions, work)
                .and_then(|()| {
                    // The source charges the finite-key journal for the work of an occupancy snapshot.
                    work.steps(self.occupied.len())
                });
        if let Err(error) = result {
            self.saved_positions.clear();
            return Err(error);
        }

        let mut occupied = OccupiedCells {
            cells: &mut self.occupied,
            log: Some(&mut self.occupied_log),
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            optimize_pass(&self.cost, positions, temperature, rng, &mut occupied, work)?;
            work.finish()
        }));
        if !matches!(result, Ok(Ok(()))) {
            positions.copy_from_slice(&self.saved_positions);
            occupied.restore();
        }
        self.occupied_log.clear();
        self.saved_positions.clear();
        result.unwrap_or_else(|panic| resume_unwind(panic))
    }
}

struct OccupiedCells<'a> {
    cells: &'a mut HashMap<Cell, usize>,
    log: Option<&'a mut Vec<(Cell, Option<usize>)>>,
}

impl OccupiedCells<'_> {
    fn set(&mut self, cell: Cell, node: Option<usize>) {
        let prior = match node {
            Some(node) => self.cells.insert(cell, node),
            None => self.cells.remove(&cell),
        };
        if let Some(log) = &mut self.log {
            log.push((cell, prior));
        }
    }

    fn restore(&mut self) {
        let log = self
            .log
            .as_mut()
            .expect("the placement pass records occupancy changes");
        for (cell, prior) in log.drain(..).rev() {
            match prior {
                Some(node) => self.cells.insert(cell, node),
                None => self.cells.remove(&cell),
            };
        }
    }
}

fn optimize_pass(
    cost: &GridCost<'_>,
    positions: &mut [Cell],
    temperature: f64,
    rng: &mut GoRand,
    occupied: &mut OccupiedCells<'_>,
    work: &mut Work<'_>,
) -> Result<(), Error> {
    let movable: Vec<_> = cost
        .adjacency
        .iter()
        .enumerate()
        .map(|(node, links)| !links.is_empty() || !cost.nears(node).is_empty())
        .collect();
    let mut order: Vec<_> = movable
        .iter()
        .enumerate()
        .filter_map(|(index, &can_move)| can_move.then_some(index))
        .collect();
    work.steps(order.len())?;
    rng.shuffle(&mut order, || work.add(1))?;

    for node in order {
        work.add(1)?;
        let previous = positions[node];
        // Zero and equal scores compare using the upstream tolerance. The
        // candidate search can move farther than the original node's location.
        occupied.set(previous, None);
        let links = &cost.adjacency[node];
        let nearby = if links.is_empty() {
            cost.nears(node)
        } else {
            &[]
        };
        let neighbors = links
            .iter()
            .map(|edge| edge.node)
            .chain(nearby.iter().copied());
        work.steps(links.len())?;
        let median = jittered_median(neighbors, positions, temperature, rng, work)?;
        // The projected raster has no fixed origin. The source visits
        // every local body to establish this before each search.
        work.steps(positions.len())?;
        let distance = nearest_distance(median, occupied.cells, work)?;
        work.steps(positions.len())?;
        let mut candidates = placement_points(median, distance, occupied.cells, work)?;
        rng.shuffle(&mut candidates, || work.add(1))?;
        move_to_best_cell(cost, positions, node, &candidates, work)?;

        if positions[node] == previous {
            let lowest = cost.prepare(node).optimizer_score(positions, work)?;
            work.steps(4)?;
            let mut neighbors = swap_candidates(previous, &movable, occupied.cells);
            rng.shuffle(&mut neighbors, || work.add(1))?;
            if let Some(neighbor) = preferred_swap(cost, positions, node, neighbors, lowest, work)?
            {
                swap_cells(positions, node, neighbor, false, work)?;
                occupied.set(positions[neighbor], Some(neighbor));
            }
        }
        occupied.set(positions[node], Some(node));
    }
    work.finish()
}

fn jittered_median(
    neighbors: impl Iterator<Item = usize> + Clone,
    positions: &[Cell],
    temperature: f64,
    rng: &mut GoRand,
    work: &mut Work,
) -> Result<Cell, Error> {
    use crate::Point;
    use optimizer_median::{Mode, Neighbor, median};

    let neighboring = neighbors.collect::<Vec<_>>();
    let center = median(
        neighboring.into_iter().map(|index| {
            let (x, y) = positions[index];
            Some(Neighbor {
                id: i64::try_from(index).expect("bounded placement node slot"),
                origin: Point {
                    x: f64::from(x),
                    y: f64::from(y),
                },
                size: Point { x: 0.0, y: 0.0 },
            })
        }),
        Mode::Sizeless,
        &mut work.0,
    )
    .map_err(optimizer_median::MedianError::into_layout_error)?;
    work.steps(positions.len())?;
    Ok((
        round_cell(center.x + (-temperature + rng.float64() * (2.0 * temperature))),
        round_cell(center.y + (-temperature + rng.float64() * (2.0 * temperature))),
    ))
}

fn round_cell(value: f64) -> i32 {
    // The flat placement node limit and bounded grid search keep coordinates
    // inside i32.
    #[allow(clippy::cast_possible_truncation)]
    let rounded = value.round() as i32;
    rounded
}

fn nearest_distance(
    median: Cell,
    occupied: &HashMap<Cell, usize>,
    work: &mut Work,
) -> Result<i32, Error> {
    for distance in 0..=MAX_SEARCH_DISTANCE {
        work.add(1)?;
        for x in (-distance..=distance).rev() {
            work.add(1)?;
            let y = distance - x.abs();
            if !occupied.contains_key(&(median.0 + x, median.1 - y))
                || !occupied.contains_key(&(median.0 + x, median.1 + y))
            {
                return Ok(distance);
            }
        }
    }
    Err(Error::UnsupportedGraph)
}

fn placement_points(
    median: Cell,
    nearest: i32,
    occupied: &HashMap<Cell, usize>,
    work: &mut Work,
) -> Result<Vec<Cell>, Error> {
    let distance = nearest + 1;
    let mut points = Vec::new();
    for x in (-distance..=distance).rev() {
        work.add(1)?;
        for y in 0..=distance - x.abs() {
            work.add(1)?;
            let above = (median.0 + x, median.1 - y);
            let below = (median.0 + x, median.1 + y);
            if y != 0 && !occupied.contains_key(&above) {
                points.push(above);
            }
            if !occupied.contains_key(&below) {
                points.push(below);
            }
        }
    }
    Ok(points)
}

fn preferred_cell(
    cost: &GridCost<'_>,
    positions: &[Cell],
    node: usize,
    candidates: &[Cell],
    work: &mut Work<'_>,
) -> Result<Cell, Error> {
    let scorer = cost.prepare(node);
    best_cell(candidates, positions[node], |candidate| {
        work.add(1)?;
        scorer.score_at(positions, candidate, work)
    })
}

fn move_to_best_cell(
    cost: &GridCost<'_>,
    positions: &mut [Cell],
    node: usize,
    candidates: &[Cell],
    work: &mut Work,
) -> Result<(), Error> {
    let previous = positions[node];
    let scorer = cost.prepare(node);
    work.steps(1)?;
    let best = best_cell(candidates, previous, |candidate| {
        work.add(1)?;
        move_cell(positions, node, candidate, work)?;
        scorer.optimizer_score(positions, work)
    })?;
    work.finish()?;
    move_cell(positions, node, best, work)
}

fn best_cell(
    candidates: &[Cell],
    previous: Cell,
    mut score_at: impl FnMut(Cell) -> Result<f64, Error>,
) -> Result<Cell, Error> {
    let mut best = None;
    let mut lowest = f64::INFINITY;
    for &candidate in candidates {
        let score = score_at(candidate)?;
        let comparison = precision_compare(score, lowest);
        if comparison == Ordering::Less || comparison == Ordering::Equal && candidate == previous {
            best = Some(candidate);
            lowest = score;
        }
    }
    best.ok_or(Error::UnsupportedGraph)
}

fn swap_candidates((x, y): Cell, movable: &[bool], occupied: &HashMap<Cell, usize>) -> Vec<usize> {
    [(x, y - 1), (x, y + 1), (x - 1, y), (x + 1, y)]
        .iter()
        .filter_map(|cell| occupied.get(cell).copied())
        .filter(|&index| movable[index])
        .collect()
}

fn preferred_swap(
    cost: &GridCost<'_>,
    positions: &mut [Cell],
    node: usize,
    candidates: Vec<usize>,
    mut lowest: f64,
    work: &mut Work,
) -> Result<Option<usize>, Error> {
    let mut best = None;
    for neighbor in candidates {
        work.add(1)?;
        let current = cost.prepare(neighbor).optimizer_score(positions, work)?;
        swap_cells(positions, node, neighbor, true, work)?;
        let score = cost.prepare(node).optimizer_score(positions, work)?;
        if precision_compare(score, lowest) == Ordering::Less
            && precision_compare(
                cost.prepare(neighbor).optimizer_score(positions, work)?,
                current,
            ) != Ordering::Greater
        {
            lowest = score;
            best = Some(neighbor);
        }
        positions.swap(node, neighbor);
    }
    work.finish()?;
    Ok(best)
}

fn move_cell(
    positions: &mut [Cell],
    node: usize,
    point: Cell,
    work: &mut Work<'_>,
) -> Result<(), Error> {
    if positions[node] == point {
        work.add(1)?;
    }
    positions[node] = point;
    Ok(())
}

fn swap_cells(
    positions: &mut [Cell],
    node: usize,
    neighbor: usize,
    trial: bool,
    work: &mut Work<'_>,
) -> Result<(), Error> {
    let snapshots = if node == neighbor { 1 } else { 2 };
    work.steps(if trial { 2 * snapshots } else { snapshots })?;
    let old = positions[node];
    let other = positions[neighbor];
    move_cell(positions, node, other, work)?;
    move_cell(positions, neighbor, old, work)
}

fn rotate_box_around(
    node: &crate::NodeGeometry,
    pivot: &crate::NodeGeometry,
    turns: usize,
    cell: Option<f64>,
) -> crate::Point {
    let mut point = crate::Point {
        x: node.x,
        y: node.y,
    };
    let snap = |value: f64| {
        if let Some(cell) = cell
            && value % cell != 0.0
        {
            return (value / cell).round() * cell;
        }
        value
    };
    for _ in 0..turns {
        let x = point.x + node.width / 2.0 - pivot.x - pivot.width / 2.0;
        let y = point.y + node.height / 2.0 - pivot.y - pivot.height / 2.0;
        let next_x = (-y + pivot.x + pivot.width / 2.0 - node.width / 2.0).round();
        let next_y = (x + pivot.y + pivot.height / 2.0 - node.height / 2.0).round();
        point = crate::Point {
            x: snap(next_x),
            y: snap(next_y),
        };
    }
    point
}

fn precision_compare(first: f64, second: f64) -> Ordering {
    if (first - second).abs() < PRECISION {
        Ordering::Equal
    } else if first < second {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

#[cfg(test)]
mod tests;
