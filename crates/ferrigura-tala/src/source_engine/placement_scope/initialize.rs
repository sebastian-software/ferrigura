// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{initialize,stress_initialize,sizeless_optimizer}.go.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{GraphArena, PreparedPlacementScope, ViewId};
use crate::initialize::{
    Cell, Grid, GridDirection, GridDirections, GridNode, InitialCandidates, placed_neighbor_median,
    placement_adjacency, preferred_direction,
};
use crate::layout_graph::Shape;
use crate::limits::{
    Cancellation, MAX_ENGINE_WORK_UNITS, MAX_OPTIMIZATION_WORK_UNITS, OptimizationError,
    OptimizationErrorKind, OptimizationWorkGuard, WorkError, WorkGuard,
};
use crate::source_engine::container_padding::ContainerPaddingScenario;
use crate::stress_initialize::distance_positions;
use crate::{Error, Point};

#[cfg(test)]
mod reachability_tests;

impl PreparedPlacementScope {
    /// Installs the local unit-grid positions, then synchronizes hidden geometry
    /// in the same arena before either optimizer starts.
    pub(crate) fn initialize_arena(
        &self,
        arena: &mut GraphArena,
        view: ViewId,
        seed: i64,
        cancellation: Cancellation<'_>,
    ) -> Result<(Grid, bool), Error> {
        let (grid, by_graph_distance) = self.initial_grid(arena, view, seed, cancellation)?;
        for (offset, node) in grid.nodes.iter().enumerate() {
            let slot = arena.view(view).nodes[offset];
            arena.node_state[slot].top_left =
                Some(arena.ordered_graph.nodes[slot].fixed_top_left.map_or(
                    Point {
                        x: f64::from(node.x),
                        y: f64::from(node.y),
                    },
                    |fixed| fixed_cell(fixed, grid.cell_size),
                ));
        }
        arena.sync_nested_geometry(view)?;
        Ok((grid, by_graph_distance))
    }

    fn initial_grid(
        &self,
        arena: &GraphArena,
        view: ViewId,
        seed: i64,
        cancellation: Cancellation<'_>,
    ) -> Result<(Grid, bool), Error> {
        let source = arena.view(view);
        let active = &source.nodes;
        let fixed: Vec<_> = active
            .iter()
            .enumerate()
            .filter_map(|(local, &slot)| {
                arena.ordered_graph.nodes[slot]
                    .fixed_top_left
                    .map(|position| (local, position))
            })
            .collect();
        let adjacency = placement_adjacency(&self.graph)?;
        if seed % 2 == 0 {
            arena
                .validate_source_view(view, cancellation, "GraphDistanceInitialization")
                .map_err(|error| error.into_layout_error())?;
            if fixed.is_empty()
                && let Some(cells) = distance_positions(&adjacency, source.edges.len(), &|| {
                    cancellation.reason().is_some()
                })?
            {
                return Ok((self.grid(source.cell_size, cells), true));
            }
        }

        arena
            .validate_source_view(view, cancellation, "InitializeNodes")
            .map_err(|error| error.into_layout_error())?;
        if active.is_empty() {
            return Ok((self.grid(source.cell_size, Vec::new()), false));
        }
        let mut position_work =
            WorkGuard::new(cancellation, "InitializeNodes", MAX_ENGINE_WORK_UNITS)
                .map_err(WorkError::into_layout_error)?;
        let captured = arena.snapshot_source_positions(active, &mut position_work)?;
        let mut reachability = WorkGuard::new(
            cancellation,
            "InitializeNodesReachability",
            MAX_ENGINE_WORK_UNITS,
        )
        .map_err(WorkError::into_layout_error)?;

        let mut local = vec![None; arena.node_state.len()];
        for (index, &slot) in active.iter().enumerate() {
            local[slot] = Some(index);
        }
        let walk = |root: usize, work: &mut WorkGuard<'_>| {
            arena
                .placement_reachable(view, active[root], work)
                .map_err(|error| error.into_layout_error())?
                .into_iter()
                .map(|slot| local[slot].ok_or(Error::InvalidGraph))
                .collect::<Result<Vec<_>, _>>()
        };

        // The tentative coordinates are private until the complete walk is
        // validated. This preserves every preexisting arena position on failure.
        let mut positions = captured
            .into_iter()
            .take(active.len())
            .map(|position| position.top_left)
            .collect::<Vec<_>>();
        let mut order = Vec::new();
        if fixed.is_empty() {
            order = walk(0, &mut reachability)?;
            for &node in order.iter().skip(1) {
                positions[node] = None;
            }
            let start = i32::try_from(active.len()).map_err(|_| Error::WorkLimit)?;
            positions[0] = Some(Point {
                x: f64::from(start),
                y: f64::from(start),
            });
        } else {
            for &(node, _) in &fixed {
                #[cfg(test)]
                reachability_tests::observe_walk(node, &positions);
                let reached = walk(node, &mut reachability)?;
                for &index in &reached {
                    positions[index] = None;
                }
                order.extend(reached);
            }
            for &(node, point) in &fixed {
                positions[node] = Some(fixed_cell(point, source.cell_size));
            }
        }

        let mut positions = positions
            .into_iter()
            .map(|point| point.map(point_to_cell).transpose())
            .collect::<Result<Vec<_>, _>>()?;
        let vessels = active
            .iter()
            .map(|slot| {
                arena
                    .clusters(view)
                    .get(slot)
                    .and_then(|id| arena.cluster_records[id.0].arrangement)
            })
            .collect::<Vec<_>>();
        let directions = GridDirections {
            authored: preferred_direction(&self.graph)?,
            vessels: &vessels,
        };
        let mut occupied: HashSet<_> = positions.iter().flatten().copied().collect();
        for index in order {
            reachability.check().map_err(WorkError::into_layout_error)?;
            if positions[index].is_some() {
                continue;
            }
            let neighbors = &adjacency[index];
            let nears = &self.nears[index];
            let median =
                placed_neighbor_median(neighbors, nears, &positions).ok_or(Error::InvalidGraph)?;
            let mut work = OptimizationWorkGuard::new(
                cancellation,
                "sizelessOptimizer.optimize",
                MAX_OPTIMIZATION_WORK_UNITS,
            )
            .map_err(optimization_error)?;
            let owning = arena.owning_container(active[index]);
            let mut origin = None;
            for (other, &slot) in active.iter().enumerate() {
                work.step().map_err(optimization_error)?;
                let record = &arena.ordered_graph.nodes[slot];
                if let Some(point) = record.fixed_top_left
                    && arena.owning_container(slot) == owning
                    && let Some(position) = positions[other]
                {
                    origin = Some(point_to_cell(Point {
                        x: ((f64::from(position.0) - point.x) / source.cell_size).round(),
                        y: ((f64::from(position.1) - point.y) / source.cell_size).round(),
                    })?);
                    break;
                }
            }
            let radius = unoccupied_distance(median, origin, &occupied, &mut work)? + 2;
            let axis_range = |position: i32| {
                let mut start = position - radius;
                if !fixed.is_empty() {
                    start = start.max(0);
                }
                start..=(position + radius)
            };
            let direction = if directions.authored.is_none()
                && arena.ordered_graph.nodes[active[index]].shape == Shape::Table
            {
                GridDirection::Table
            } else {
                directions.at(index)
            };
            positions[index] = InitialCandidates {
                index,
                neighbors,
                nears,
                positions: &positions,
                occupied: &occupied,
                direction,
            }
            .choose([axis_range(median.0), axis_range(median.1)], || {
                reachability.check().map_err(WorkError::into_layout_error)
            })?;
            if let Some(point) = positions[index] {
                occupied.insert(point);
            }
        }
        let positions = positions
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or(Error::InvalidGraph)?;
        reachability
            .finish()
            .map_err(WorkError::into_layout_error)?;
        Ok((self.grid(source.cell_size, positions), false))
    }

    fn grid(&self, cell_size: f64, positions: Vec<Cell>) -> Grid {
        Grid {
            cell_size,
            nodes: self
                .graph
                .nodes
                .iter()
                .zip(positions)
                .map(|(node, (x, y))| GridNode {
                    id: node.id.clone(),
                    x,
                    y,
                })
                .collect(),
        }
    }
}

fn unoccupied_distance(
    (x, y): Cell,
    origin: Option<Cell>,
    occupied: &HashSet<Cell>,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<i32, Error> {
    let free = |point: Cell| {
        origin.is_none_or(|min| point.0 >= min.0 && point.1 >= min.1) && !occupied.contains(&point)
    };
    for distance in 0_i32..=100 {
        work.step().map_err(optimization_error)?;
        for dx in (-distance..=distance).rev() {
            work.step().map_err(optimization_error)?;
            let dy = distance - dx.abs();
            if (dy != 0 && free((x + dx, y - dy))) || free((x + dx, y + dy)) {
                return Ok(distance);
            }
        }
    }
    Err(Error::InvalidGraph)
}

fn fixed_cell(position: Point, cell_size: f64) -> Point {
    let factor = cell_size * 3.0;
    Point {
        x: (position.x / factor).ceil(),
        y: (position.y / factor).ceil(),
    }
}

fn optimization_error(error: OptimizationError) -> Error {
    match error.kind {
        OptimizationErrorKind::Cancelled(_) => Error::Cancelled,
        OptimizationErrorKind::MissingContext => Error::InvalidGraph,
        OptimizationErrorKind::ArithmeticOverflow | OptimizationErrorKind::Limit(_) => {
            Error::WorkLimit
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
pub(super) fn point_to_cell(point: Point) -> Result<Cell, Error> {
    // Keep subtraction, the 100-cell search, and median sums within i32.
    const LIMIT: f64 = (i32::MAX / 4) as f64;
    if [point.x, point.y]
        .into_iter()
        .all(|value| value.fract() == 0.0 && value.abs() <= LIMIT)
    {
        Ok((point.x as i32, point.y as i32))
    } else {
        Err(Error::InvalidGraph)
    }
}

/// Authored source arena and the active local graph after view splitting.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitialScopeScenario {
    fixture: ContainerPaddingScenario,
    active: Vec<usize>,
    positions: Vec<Option<Point>>,
    seed: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialScopeCheckpoint {
    failed: bool,
    by_graph_distance: bool,
    cell_size: f64,
    positions: Vec<Option<Point>>,
    dimensions: Vec<[f64; 2]>,
}

/// Captures the source grid and synchronized hidden geometry.
/// # Errors
/// Returns an error for malformed fixture references.
pub fn initial_scope_checkpoints(
    input: Vec<InitialScopeScenario>,
) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(|scenario| {
            let (mut arena, _) = scenario.fixture.into_measured()?;
            let count = arena.node_state.len();
            if scenario.active.iter().any(|&slot| slot >= count)
                || scenario.positions.len() != count
            {
                return Err(Error::InvalidGraph);
            }
            let view = arena.root();
            arena.view_mut(view).nodes = scenario.active;
            arena.compute_cell_size(view);
            for (node, top_left) in arena.node_state.iter_mut().zip(scenario.positions) {
                node.top_left = top_left;
            }
            let scope = PreparedPlacementScope::from_view(&arena, view, None, None)?;
            let result =
                scope.initialize_arena(&mut arena, view, scenario.seed, Cancellation::None);
            Ok(InitialScopeCheckpoint {
                failed: result.is_err(),
                by_graph_distance: result.is_ok_and(|(_, mode)| mode),
                cell_size: arena.view(view).cell_size,
                positions: arena
                    .node_state
                    .into_iter()
                    .map(|state| state.top_left)
                    .collect(),
                dimensions: arena
                    .ordered_graph
                    .nodes
                    .into_iter()
                    .map(|node| [node.width, node.height])
                    .collect(),
            })
        })
        .collect::<Result<Vec<_>, Error>>()
}
