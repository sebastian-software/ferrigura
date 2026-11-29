// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

use serde::Serialize;

use super::compaction::{MAX_QUIET_SIZED_PASSES, MAX_SIZED_PHASE_WORK, Step, iteration_number};
use crate::{
    Error, Graph, NodeGeometry,
    geometry::Box,
    go_rand::GoRand,
    initialize::{Cell as GridCell, Grid, GridNode},
    layout_graph::source_views::compaction::CompactionAxis,
    limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard},
    sizeless::{
        COMPACTION_ITERATION, GridIteration, GridWork, PlacementOrder, order_ranks,
        run_initialized,
        transition::{SourceAdjacentGap, initial_transition_with_incidence},
    },
};

/// Ordered, prescaled local inputs from the owner's placement scope.
pub(crate) struct OrthogonalScope<'a> {
    pub graph: &'a Graph,
    pub incidence: &'a [Vec<SourceAdjacentGap>],
    pub order: PlacementOrder<'a>,
    pub entity_ids: &'a [i64],
    pub ancestor_obstacles: &'a [Box],
    pub separate_loop_corners: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializedScope<'a> {
    pub grid: &'a Grid,
    pub by_graph_distance: bool,
    pub next_random: String,
    pub obstacle_order: &'a [usize],
    pub entity_order: &'a [usize],
    pub entity_ids: &'a [i64],
    pub dimensions: Vec<[f64; 2]>,
    pub edge_endpoints: Vec<[&'a str; 2]>,
}

#[derive(Serialize)]
#[serde(tag = "stage", content = "state", rename_all = "camelCase")]
pub enum OrthogonalCheckpoint<'a> {
    Initialized(InitializedScope<'a>),
    FirstSizelessPass(&'a Grid),
    Sizeless(&'a Grid),
    SizedTransition(&'a [NodeGeometry]),
    SizedPass {
        iteration: usize,
        positions: Vec<[f64; 2]>,
    },
    SizedCompaction {
        iteration: usize,
        positions: Vec<[f64; 2]>,
    },
    SettlingPass {
        iteration: usize,
        positions: Vec<[f64; 2]>,
    },
    SizedPhase(&'a [NodeGeometry]),
}

pub(crate) enum LocalOperation<'a> {
    GridPass {
        positions: &'a mut [GridCell],
        temperature: f64,
        rng: &'a mut GoRand,
    },
    GridCompaction(CompactionAxis, &'a mut [GridCell]),
    SizedTransition(&'a mut [NodeGeometry]),
    SizedSetup {
        obstacle_count: usize,
    },
    SizedPass {
        bodies: &'a mut [NodeGeometry],
        temperature: f64,
        obstacles: &'a [Box],
        rng: &'a mut GoRand,
        changed: &'a mut bool,
    },
    BeginSizedExternalChanges,
    EndSizedExternalChanges,
    SizedCompaction(CompactionAxis, f64, &'a mut [NodeGeometry]),
    JoinSized(&'a mut [NodeGeometry]),
    SyncHerdFences,
}

/// The local source call sequence, entered after splitting the current level.
pub(crate) fn place_nodes_orthogonally(
    scope: OrthogonalScope<'_>,
    (grid, by_graph_distance): (Grid, bool),
    idle: bool,
    seed: i64,
    cancellation: Cancellation<'_>,
    mut external: impl FnMut(LocalOperation<'_>) -> Result<(), Error>,
    mut observe: impl FnMut(OrthogonalCheckpoint<'_>),
) -> Result<Vec<NodeGeometry>, Error> {
    let guard = WorkGuard::new(cancellation, "PlaceNodes", MAX_ENGINE_WORK_UNITS)
        .map_err(WorkError::into_layout_error)?;
    let check = || guard.check().map_err(WorkError::into_layout_error);
    let graph = scope.graph;
    let ranks = order_ranks(graph.nodes.len(), scope.order.entities)?;
    let rng = GoRand::new(seed);
    observe(OrthogonalCheckpoint::Initialized(InitializedScope {
        grid: &grid,
        by_graph_distance,
        next_random: rng.peek_int63().to_string(),
        obstacle_order: scope.order.obstacles,
        entity_order: scope.order.entities,
        entity_ids: scope.entity_ids,
        dimensions: graph
            .nodes
            .iter()
            .map(|body| [body.width, body.height])
            .collect(),
        edge_endpoints: graph
            .edges
            .iter()
            .map(|edge| [edge.source.as_str(), edge.target.as_str()])
            .collect(),
    }));

    let phase = run_initialized(
        grid,
        rng,
        false,
        idle,
        |positions, work| match work {
            GridWork::Optimize { temperature, rng } => external(LocalOperation::GridPass {
                positions,
                temperature,
                rng,
            }),
            GridWork::Compact(axis) => {
                external(LocalOperation::GridCompaction(source_axis(axis), positions))
            }
        },
        |iteration| {
            let GridIteration::FirstPass(grid, positions) = iteration else {
                return check();
            };
            let placed = Grid {
                cell_size: grid.cell_size,
                nodes: grid
                    .nodes
                    .iter()
                    .zip(positions)
                    .map(|(node, &(x, y))| GridNode {
                        id: node.id.clone(),
                        x,
                        y,
                    })
                    .collect(),
            };
            observe(OrthogonalCheckpoint::FirstSizelessPass(&placed));
            Ok(())
        },
    )?;
    observe(OrthogonalCheckpoint::Sizeless(&phase.grid));

    check()?;
    let mut state = initial_transition_with_incidence(
        graph,
        ranks,
        phase,
        scope.separate_loop_corners,
        Some(scope.incidence),
    )?;
    external(LocalOperation::SizedTransition(&mut state.nodes))?;
    observe(OrthogonalCheckpoint::SizedTransition(&state.nodes));
    check()?;
    external(LocalOperation::SizedSetup {
        obstacle_count: scope.ancestor_obstacles.len(),
    })?;
    external(LocalOperation::SyncHerdFences)?;
    let phase = &mut state.phase;
    let iterations = phase.iterations;
    let first = iterations / 2 + 1;
    let mut end = iterations;
    let mut temperature = phase.temperature;
    let mut cooling = phase.cooling;
    let mut axis = phase.next_compaction;
    if !graph.edges.is_empty() {
        let maximum = (MAX_SIZED_PHASE_WORK / (2 * graph.edges.len())).max(1);
        if end - first > maximum {
            end = first + maximum;
            cooling = (0.2 / temperature).powf(1.0 / iteration_number(maximum)?);
        }
    }
    let mut quiet = 0;
    for i in first..end {
        check()?;
        let mut changed = false;
        if !idle || i == first {
            external(LocalOperation::SizedPass {
                bodies: &mut state.nodes,
                temperature,
                obstacles: scope.ancestor_obstacles,
                rng: &mut phase.rng,
                changed: &mut changed,
            })?;
        }
        if !idle && changed {
            quiet = 0;
        } else if !idle {
            quiet += 1;
            if quiet >= MAX_QUIET_SIZED_PASSES {
                break;
            }
        }
        observe_sized(&mut observe, Step::Pass, i, &state.nodes);
        if i % COMPACTION_ITERATION == 0 {
            external(LocalOperation::BeginSizedExternalChanges)?;
            let virtual_iteration = first + (i - first) * (iterations - first) / (end - first);
            let remaining = iteration_number(iterations - virtual_iteration)?;
            let factor =
                (1.0 + 2.0 * (remaining - 30.0) / (0.5 * iteration_number(iterations)?)).max(1.0);
            external(LocalOperation::SizedCompaction(
                source_axis(axis),
                factor,
                &mut state.nodes,
            ))?;
            axis = axis.opposite();
            external(LocalOperation::JoinSized(&mut state.nodes))?;
            external(LocalOperation::SyncHerdFences)?;
            external(LocalOperation::EndSizedExternalChanges)?;
            observe_sized(&mut observe, Step::Compaction, i, &state.nodes);
        }
        temperature *= cooling;
    }
    external(LocalOperation::BeginSizedExternalChanges)?;
    external(LocalOperation::JoinSized(&mut state.nodes))?;
    external(LocalOperation::SyncHerdFences)?;
    external(LocalOperation::EndSizedExternalChanges)?;
    if !idle {
        for i in 0..10 {
            let mut changed = false;
            external(LocalOperation::SizedPass {
                bodies: &mut state.nodes,
                temperature: 0.0,
                obstacles: scope.ancestor_obstacles,
                rng: &mut phase.rng,
                changed: &mut changed,
            })?;
            observe_sized(&mut observe, Step::SettlingPass, i, &state.nodes);
            if !changed {
                break;
            }
        }
    }
    check()?;
    observe(OrthogonalCheckpoint::SizedPhase(&state.nodes));
    Ok(state.nodes)
}

fn observe_sized(
    observe: &mut impl FnMut(OrthogonalCheckpoint<'_>),
    step: Step,
    iteration: usize,
    bodies: &[NodeGeometry],
) {
    let positions = bodies.iter().map(|body| [body.x, body.y]).collect();
    observe(match step {
        Step::Pass => OrthogonalCheckpoint::SizedPass {
            iteration,
            positions,
        },
        Step::Compaction => OrthogonalCheckpoint::SizedCompaction {
            iteration,
            positions,
        },
        Step::SettlingPass => OrthogonalCheckpoint::SettlingPass {
            iteration,
            positions,
        },
    });
}

fn source_axis(axis: crate::sizeless::compaction::Axis) -> CompactionAxis {
    match axis {
        crate::sizeless::compaction::Axis::Horizontal => CompactionAxis::Horizontal,
        crate::sizeless::compaction::Axis::Vertical => CompactionAxis::Vertical,
    }
}

/// Captures local source phase boundaries using real Ferrigura measurements.
///
/// # Errors
/// Returns a translation, prescale, or local placement error.
pub fn orthogonal_checkpoints_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<serde_json::Value>, Error> {
    use crate::source_engine::placement_scope::{
        LocalMaintenance, install_sized_positions, measured_root_scopes,
    };

    let (mut arena, scopes, mut transactions) = measured_root_scopes(input, seed)?;
    let mut checkpoints = Vec::new();
    let mut serialization = Ok(());
    for component in scopes {
        let idle = component.optimizer.idle();
        let mut maintenance = LocalMaintenance::new(component.view, None, &[], component.optimizer);
        let nodes = place_nodes_orthogonally(
            component.prepared.orthogonal(&[]),
            component.initialized,
            idle,
            seed,
            Cancellation::None,
            |operation| {
                maintenance.apply(&mut arena, operation, Cancellation::None, &mut transactions)
            },
            |event| {
                serialization = serialization.and_then(|()| {
                    checkpoints.push(serde_json::to_value(event).map_err(|_| Error::InvalidGraph)?);
                    Ok(())
                });
            },
        )?;
        install_sized_positions(&mut arena, component.view, &nodes)?;
    }
    serialization?;
    Ok(checkpoints)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::limits::CancelReason;

    #[test]
    fn cancellation_at_a_source_boundary_prevents_later_placement_steps() {
        #[derive(serde::Deserialize)]
        struct Fixture {
            name: String,
            graph: Graph,
        }
        let fixtures: Vec<Fixture> =
            serde_json::from_str(include_str!("../../initialize/fixtures.json")).unwrap();
        let fixture = fixtures
            .iter()
            .find(|fixture| fixture.name == "Cyclic observatory services")
            .unwrap();
        for boundary in [0, 1, 2, 3, 4] {
            let (mut arena, mut scopes, mut transactions) =
                crate::source_engine::placement_scope::measured_root_scopes(&fixture.graph, 1)
                    .unwrap();
            assert_eq!(scopes.len(), 1);
            let component = scopes.pop().unwrap();
            let cancel = Cell::new(false);
            let poll = || cancel.get().then_some(CancelReason::Cancelled);
            let mut steps = 0;
            let idle = component.optimizer.idle();
            let mut maintenance = crate::source_engine::placement_scope::LocalMaintenance::new(
                component.view,
                None,
                &[],
                component.optimizer,
            );
            let result = place_nodes_orthogonally(
                component.prepared.orthogonal(&[]),
                component.initialized,
                idle,
                1,
                Cancellation::Poll(&poll),
                |operation| {
                    maintenance.apply(
                        &mut arena,
                        operation,
                        Cancellation::Poll(&poll),
                        &mut transactions,
                    )
                },
                |_| {
                    steps += 1;
                    if steps == boundary {
                        cancel.set(true);
                    }
                },
            );
            if boundary == 0 {
                assert!(result.is_ok());
                assert!(steps > 4);
            } else {
                assert_eq!(result, Err(Error::Cancelled));
                assert_eq!(steps, boundary);
            }
        }
    }
}
