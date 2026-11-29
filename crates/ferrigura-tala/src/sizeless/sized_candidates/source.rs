// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

use serde::Serialize;

use super::{
    FrameScoring, SizedOptimizer,
    compaction::{SizedMaintenance, Step, run_sized_optimizer_with_checks},
    frames::set_frame_metadata,
};
use crate::{
    Error, Graph, NodeGeometry, Point,
    go_rand::GoRand,
    initialize::{Cell as GridCell, Grid, GridNode},
    layout_graph::{HerdSide, source_views::CompactionAxis},
    limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard},
    quality::Box,
    sizeless::{
        ClusterLink, CommonUncle, GridIteration, GridPlacementLimit, GridWork, HerdFence,
        PlacementOrder, TablePorts, order_ranks, ordered_nears, run_initialized,
        transition::{SourceAdjacentGap, initial_transition_with_incidence},
    },
};

/// Ordered, prescaled local inputs from the owner's placement scope.
pub(crate) struct OrthogonalScope<'a> {
    pub graph: &'a Graph,
    pub incidence: &'a [Vec<SourceAdjacentGap>],
    pub source_terminal_captions: &'a [bool],
    pub source_spacing: &'a [crate::layout_graph::source_views::SourceNodeSpacing],
    pub order: PlacementOrder<'a>,
    pub entity_ids: &'a [i64],
    pub nears: &'a [Vec<usize>],
    pub herds: &'a [Option<HerdSide>],
    pub common_uncles: &'a [Vec<CommonUncle>],
    pub placement_limits: &'a [GridPlacementLimit],
    pub ancestor_obstacles: &'a [Box],
    pub clusters: &'a [Option<ClusterLink>],
    pub frames: Option<FrameScoring<'a>>,
    pub scoped_container: bool,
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

#[derive(Default)]
pub(crate) struct SourceSizedSetup {
    pub(crate) fixed_origin: Option<Point>,
    pub(crate) table_ports: Option<TablePorts>,
    pub(crate) long_distance: Vec<Vec<(usize, [i64; 2])>>,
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
        data: &'a mut SourceSizedSetup,
    },
    SizedCompaction(CompactionAxis, f64, &'a mut [NodeGeometry]),
    JoinSized(&'a mut [NodeGeometry]),
    SyncHerdFences(&'a [NodeGeometry], &'a mut [Option<HerdFence>]),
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
    let nears = ordered_nears(scope.nears, &ranks)?;
    if !scope.herds.is_empty() && scope.herds.len() != graph.nodes.len() {
        return Err(Error::InvalidGraph);
    }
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
    let mut setup = SourceSizedSetup::default();
    external(LocalOperation::SizedSetup {
        obstacle_count: scope.ancestor_obstacles.len(),
        data: &mut setup,
    })?;
    let mut optimizer = SizedOptimizer::from_transition(graph, state, scope.order.obstacles)?;
    optimizer.source_long_distance = setup.long_distance;
    if let Some(tables) = setup.table_ports {
        optimizer.scorer.install_source_table_ports(tables);
    }
    optimizer.placement_limits = scope.placement_limits.to_vec();
    optimizer.source_spacing = scope.source_spacing.to_vec();
    optimizer
        .scorer
        .set_source_terminal_captions(scope.source_terminal_captions);
    optimizer.fixed_origin = setup.fixed_origin;
    optimizer.source_idle = Some(idle);
    optimizer.ancestor_obstacles = scope.ancestor_obstacles.to_vec();
    optimizer.checked_offsets = (graph.nodes.len() > 10).then(Default::default);
    optimizer
        .scorer
        .set_source_common_uncles(scope.common_uncles.to_vec());
    if !scope.herds.is_empty() || !nears.is_empty() {
        optimizer
            .scorer
            .set_source_proximity(nears, scope.herds.to_vec());
    }
    optimizer.scorer.set_clusters(scope.clusters);
    optimizer
        .scorer
        .set_scoped_container(scope.scoped_container);
    if let Some(frames) = scope.frames {
        set_frame_metadata(&mut optimizer, frames.ids, frames.abductions)?;
        optimizer
            .scorer
            .set_frames(frames.ids, frames.descendants, frames.abductions)?;
    }

    run_sized_optimizer_with_checks(
        &mut optimizer,
        graph.edges.len(),
        false,
        check,
        |optimizer, operation| {
            let positions = &mut optimizer.state.nodes;
            external(match operation {
                SizedMaintenance::Compact(axis, factor) => {
                    LocalOperation::SizedCompaction(source_axis(axis), factor, positions)
                }
                SizedMaintenance::Join => LocalOperation::JoinSized(positions),
                SizedMaintenance::SyncHerdFences => LocalOperation::SyncHerdFences(
                    positions,
                    optimizer.scorer.source_herd_fences_mut(),
                ),
            })
        },
        |step, iteration, bodies| {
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
        },
    )?;
    check()?;
    observe(OrthogonalCheckpoint::SizedPhase(&optimizer.state.nodes));
    Ok(optimizer.state.nodes)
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
