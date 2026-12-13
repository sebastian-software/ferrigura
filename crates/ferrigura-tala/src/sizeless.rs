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

#[cfg(any(test, feature = "oracle-probes"))]
use crate::Layout;
use crate::NodeGeometry;
pub(crate) use crate::geometry::placement_precision_compare as precision_compare;
use crate::go_rand::GoRand;
use crate::initialize::{
    Cell, Grid, GridDirection, GridDirections, Neighbor, edge_cost, initialize_for_seed,
    near_distance, placement_adjacency, preferred_direction,
};
use crate::layout_graph::Arrangement;
use crate::{Error, Graph};

mod compaction;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) mod dejitter;
#[cfg(any(test, feature = "oracle-probes"))]
mod direct;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) mod measured;
mod optimizer_median;
#[cfg(any(test, feature = "oracle-probes"))]
mod refinement;
mod scorer_input;
mod sized_candidates;
mod sized_cost;

mod transition;

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use self::direct::{direct_flat_component_for_trial, directed_mirror_axes};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use self::refinement::{
    CompoundGroups, CompoundProximity, CompoundSwapCheckpoint, optimize_local_clusters,
    refine_compound,
};
pub use self::sized_candidates::source;
pub(crate) use self::sized_candidates::{
    MAX_PLACEMENT_CANDIDATES, checked_offsets::CheckedOffsets,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use self::sized_candidates::{ScopedCosts, optimize_scoped_bodies};
#[cfg(test)]
pub(crate) use self::sized_cost::CommonUncle;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use self::transition::clear_rotated_scope;
use crate::Point;

pub use crate::placement::combine_flat_components;

/// Repack positioned components using the packing module.
///
/// # Errors
/// Returns an error when the input geometry or packing work is invalid.
#[cfg(any(test, feature = "oracle-probes"))]
pub fn repack_flat_components(
    graph: &Graph,
    bodies: &mut [NodeGeometry],
    authored_order: &[usize],
) -> Result<(), Error> {
    crate::placement::repack::repack_flat_components(graph, bodies, authored_order)
}

/// Repack positioned components together with their completed routes.
///
/// # Errors
/// Returns an error when the input routes or packing work is invalid.
#[cfg(any(test, feature = "oracle-probes"))]
pub fn repack_flat_routes(
    graph: &Graph,
    layout: &mut Layout,
    authored_order: &[usize],
) -> Result<(), Error> {
    crate::placement::repack::repack_flat_routes(graph, layout, authored_order)
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use self::dejitter::dejitter_compound_routes_in_order;

#[cfg(any(test, feature = "oracle-probes"))]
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
};
pub use self::{
    sized_candidates::{
        FrameScoring, SizedCandidates, SizedStep, first_sized_candidates,
        first_sized_candidates_with_frames, first_sized_compaction, first_sized_edge_costs,
        first_sized_frame_edge_costs, first_sized_move, first_sized_pass,
        first_sized_pass_with_proximity, optimize_sized_frames, optimize_sized_phase,
        optimize_sized_with_proximity, sized_phase_snapshots,
    },
    transition::{transition_to_sized, transition_with_nears},
};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use refinement::Stage as RefinementStage;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use refinement::{
    ClusterMember, ClusterRefinement, RefinementTopology, refine_component,
};
#[cfg(any(test, feature = "oracle-probes"))]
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

struct Work(crate::limits::OptimizationWorkGuard<'static>);

impl Work {
    const fn new(limit: u64) -> Self {
        Self(crate::limits::OptimizationWorkGuard::uncancellable(
            "OptimizePlacement",
            limit,
        ))
    }

    fn add(&mut self, count: usize) -> Result<(), Error> {
        let count = u64::try_from(count).map_err(|_| Error::WorkLimit)?;
        let result = if count == 1 {
            self.0.step()
        } else {
            self.0.add(count)
        };
        result.map_err(|_| Error::WorkLimit)
    }
}

impl sized_cost::ScoreWork for Work {
    fn charge(&mut self, units: usize) -> Result<(), Error> {
        self.add(units)
    }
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

// Both placement paths start with the measured bodies at the final unit-grid coordinates.
fn initial_sized_bodies(graph: &Graph, grid: &Grid) -> Vec<NodeGeometry> {
    graph
        .nodes
        .iter()
        .zip(&grid.nodes)
        .map(|(node, location)| NodeGeometry {
            id: node.id.clone(),
            x: f64::from(location.x),
            y: f64::from(location.y),
            width: node.width,
            height: node.height,
        })
        .collect()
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
    #[cfg(test)]
    source_common_uncles: &'a [Vec<CommonUncle>],
    placement_limits: &'a [GridPlacementLimit],
    measured: &'a [crate::Node],
    directions: GridDirections<'a>,
    penalize_direction: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct GridPlacementLimit {
    pub fixed: Option<Point>,
    pub anchor: Option<usize>,
    pub in_tree: bool,
}

impl GridCost<'_> {
    fn nears(&self, node: usize) -> &[usize] {
        self.nears.get(node).map_or(&[], Vec::as_slice)
    }

    fn movable(&self, node: usize) -> bool {
        self.placement_limits
            .get(node)
            .is_none_or(|entry| entry.fixed.is_none() && !entry.in_tree)
            && (!self.adjacency[node].is_empty() || !self.nears(node).is_empty())
    }

    fn fixed_origin(&self, node: usize, positions: &[Cell], cell: f64) -> Option<Point> {
        let anchor = self.placement_limits.get(node)?.anchor?;
        let fixed = self.placement_limits[anchor].fixed?;
        let (x, y) = positions[anchor];
        Some(Point {
            x: (f64::from(x) - fixed.x) / cell,
            y: (f64::from(y) - fixed.y) / cell,
        })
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
            #[cfg(test)]
            source_common_uncles: self.source_common_uncles.get(node).map(Vec::as_slice),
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
    #[cfg(test)]
    source_common_uncles: Option<&'a [CommonUncle]>,
    measured: &'a [crate::Node],
    direction: GridDirection,
    penalize_direction: bool,
}

impl GridNodeCost<'_> {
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
        let geometry = |index| {
            let node: &crate::Node = &self.measured[index];
            let (x, y) = at(index);
            let origin = crate::Point {
                x: f64::from(x),
                y: f64::from(y),
            };
            (
                sized_cost::Bounds::rectangle(origin, node.width, node.height),
                [node.width, node.height],
            )
        };
        #[cfg(test)]
        if let Some(siblings) = self.source_common_uncles {
            return Ok(total + sized_cost::source_uncle_penalty(siblings, 1.0, geometry, work)?);
        }
        if let Some(siblings) = self.common_uncles {
            total += sized_cost::uncle_penalty(siblings, 1.0, geometry, work)?;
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
    let grid = initialize_for_seed(graph, nears, seed, vessels)?;
    let adjacency = placement_adjacency(graph)?;
    let cost = grid_cost(graph, &adjacency, nears, common_uncles, vessels)?;
    let idle = graph.edges.is_empty() && nears.iter().all(Vec::is_empty);
    let grid_cell_size = grid.cell_size;
    run_initialized(
        grid,
        GoRand::new(seed),
        first_pass_only,
        idle,
        |positions, action| match action {
            GridWork::Optimize { temperature, rng } => {
                optimize_pass(&cost, positions, grid_cell_size, temperature, rng)
            }
            GridWork::Compact(axis) => compaction::compact(&cost, positions, axis, ranks),
        },
        |_| Ok(()),
    )
}

fn grid_cost<'a>(
    graph: &'a Graph,
    adjacency: &'a [Vec<Neighbor>],
    nears: &'a [Vec<usize>],
    common_uncles: &'a [Vec<usize>],
    vessels: &'a [Option<Arrangement>],
) -> Result<GridCost<'a>, Error> {
    Ok(GridCost {
        adjacency,
        nears,
        common_uncles,
        #[cfg(test)]
        source_common_uncles: &[],
        placement_limits: &[],
        measured: &graph.nodes,
        directions: GridDirections {
            authored: preferred_direction(graph)?,
            vessels,
        },
        penalize_direction: true,
    })
}

enum GridIteration<'a> {
    BeforeWork,
    FirstPass(&'a Grid, &'a [Cell]),
}

enum GridWork<'a> {
    Optimize {
        temperature: f64,
        rng: &'a mut GoRand,
    },
    Compact(compaction::Axis),
}

fn run_initialized(
    mut grid: Grid,
    mut rng: GoRand,
    first_pass_only: bool,
    idle: bool,
    mut apply: impl FnMut(&mut [Cell], GridWork<'_>) -> Result<(), Error>,
    mut checkpoint: impl FnMut(GridIteration<'_>) -> Result<(), Error>,
) -> Result<PhaseState, Error> {
    let size = f64::from(u32::try_from(grid.nodes.len()).map_err(|_| Error::WorkLimit)?).sqrt();
    let mut temperature = 2.0 * size;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let iterations = (ITERATIONS_PER_SQRT_NODE * size) as usize;
    let passes = if first_pass_only { 1 } else { iterations / 2 };
    let iteration_count = u32::try_from(iterations).map_err(|_| Error::WorkLimit)?;
    let cooling = (0.2 / temperature).powf(1.0 / f64::from(iteration_count));
    let mut positions = grid
        .nodes
        .iter()
        .map(|node| (node.x, node.y))
        .collect::<Vec<_>>();
    let mut axis = compaction::Axis::Horizontal;
    for pass in 0..passes {
        checkpoint(GridIteration::BeforeWork)?;
        if !idle {
            apply(
                &mut positions,
                GridWork::Optimize {
                    temperature,
                    rng: &mut rng,
                },
            )?;
        }
        if pass == 0 {
            checkpoint(GridIteration::FirstPass(&grid, &positions))?;
        }
        if !first_pass_only && pass % COMPACTION_ITERATION == 0 {
            checkpoint(GridIteration::BeforeWork)?;
            apply(&mut positions, GridWork::Compact(axis))?;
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

fn optimize_pass(
    cost: &GridCost<'_>,
    positions: &mut [Cell],
    cell_size: f64,
    temperature: f64,
    rng: &mut GoRand,
) -> Result<(), Error> {
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let movable: Vec<_> = (0..positions.len())
        .map(|node| cost.movable(node))
        .collect();
    let mut order: Vec<_> = movable
        .iter()
        .enumerate()
        .filter_map(|(index, &can_move)| can_move.then_some(index))
        .collect();
    work.add(order.len())?;
    rng.shuffle(&mut order, || work.add(1))?;

    let mut occupied: HashMap<_, _> = positions
        .iter()
        .enumerate()
        .map(|(index, cell)| (*cell, index))
        .collect();
    for node in order {
        work.add(1)?;
        let previous = positions[node];
        // Zero and equal scores compare using the upstream tolerance. The
        // candidate search can move farther than the original node's location.
        occupied.remove(&previous);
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
        let origin = cost.fixed_origin(node, positions, cell_size);
        let median = jittered_median(neighbors, positions, temperature, origin, rng, &mut work)?;
        let floor = origin.map(|point| (round_cell(point.x), round_cell(point.y)));
        let distance = nearest_distance(median, floor, &occupied, &mut work)?;
        let mut candidates = placement_points(median, distance, floor, &occupied, &mut work)?;
        rng.shuffle(&mut candidates, || work.add(1))?;
        positions[node] = preferred_cell(cost, positions, node, &candidates, &mut work)?;

        if positions[node] == previous {
            let mut neighbors = swap_candidates(previous, &movable, &occupied);
            rng.shuffle(&mut neighbors, || work.add(1))?;
            if let Some(neighbor) = preferred_swap(cost, positions, node, neighbors, &mut work)? {
                positions.swap(node, neighbor);
                occupied.insert(positions[neighbor], neighbor);
            }
        }
        occupied.insert(positions[node], node);
    }
    Ok(())
}

fn jittered_median(
    neighbors: impl Iterator<Item = usize> + Clone,
    positions: &[Cell],
    temperature: f64,
    origin: Option<Point>,
    rng: &mut GoRand,
    work: &mut Work,
) -> Result<Cell, Error> {
    let mut xs: Vec<_> = neighbors.clone().map(|node| positions[node].0).collect();
    let mut ys: Vec<_> = neighbors.map(|node| positions[node].1).collect();
    let median = if let ([x], [y]) = (xs.as_slice(), ys.as_slice()) {
        optimizer_median::optimizer_singleton_median(
            Some(Point {
                x: f64::from(*x),
                y: f64::from(*y),
            }),
            None,
            &mut work.0,
        )
        .map_err(optimizer_median::MedianError::into_layout_error)?
    } else {
        work.add(xs.len())?;
        Point {
            x: axis_median(&mut xs),
            y: axis_median(&mut ys),
        }
    };
    let mut coordinate = |median: f64, floor: Option<f64>| {
        let start = floor
            .filter(|&floor| median < floor)
            .map_or(median, |floor| floor + temperature);
        let perturbed = start + (-temperature + rng.float64() * (2.0 * temperature));
        round_cell(floor.map_or(perturbed, |floor| perturbed.max(floor)))
    };
    Ok((
        coordinate(median.x, origin.map(|p| p.x)),
        coordinate(median.y, origin.map(|p| p.y)),
    ))
}

fn axis_median(coordinates: &mut [i32]) -> f64 {
    coordinates.sort_unstable();
    let middle = coordinates.len() / 2;
    let right = f64::from(coordinates[middle]) + 0.5;
    if coordinates.len().is_multiple_of(2) {
        (right + f64::from(coordinates[middle - 1])) / 2.0
    } else {
        right
    }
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
    floor: Option<Cell>,
    occupied: &HashMap<Cell, usize>,
    work: &mut Work,
) -> Result<i32, Error> {
    for distance in 0..=MAX_SEARCH_DISTANCE {
        work.add(1)?;
        for x in (-distance..=distance).rev() {
            work.add(1)?;
            let y = distance - x.abs();
            if available_cell((median.0 + x, median.1 - y), floor, occupied)
                || available_cell((median.0 + x, median.1 + y), floor, occupied)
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
    floor: Option<Cell>,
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
            if y != 0 && available_cell(above, floor, occupied) {
                points.push(above);
            }
            if available_cell(below, floor, occupied) {
                points.push(below);
            }
        }
    }
    Ok(points)
}

fn available_cell(cell: Cell, floor: Option<Cell>, occupied: &HashMap<Cell, usize>) -> bool {
    floor.is_none_or(|floor| cell.0 >= floor.0 && cell.1 >= floor.1)
        && !occupied.contains_key(&cell)
}

fn preferred_cell(
    cost: &GridCost<'_>,
    positions: &[Cell],
    node: usize,
    candidates: &[Cell],
    work: &mut Work,
) -> Result<Cell, Error> {
    let previous = positions[node];
    let scorer = cost.prepare(node);
    let mut best = None;
    let mut lowest = f64::INFINITY;
    for &candidate in candidates {
        work.add(1)?;
        let score = scorer.score_at(positions, candidate, work)?;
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
    work: &mut Work,
) -> Result<Option<usize>, Error> {
    let mut lowest = cost.score(positions, node, work)?;
    let mut best = None;
    for neighbor in candidates {
        work.add(1)?;
        let current = cost.score(positions, neighbor, work)?;
        positions.swap(node, neighbor);
        let score = cost.score(positions, node, work)?;
        if precision_compare(score, lowest) == Ordering::Less
            && precision_compare(cost.score(positions, neighbor, work)?, current)
                != Ordering::Greater
        {
            lowest = score;
            best = Some(neighbor);
        }
        positions.swap(node, neighbor);
    }
    Ok(best)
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

#[cfg(test)]
mod tests;
