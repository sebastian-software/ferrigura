// SPDX-License-Identifier: MPL-2.0
// Go/Rust observations of the prepared source arena and local placement.

use serde::{Deserialize, Serialize};

use super::container_padding::ContainerPaddingScenario;
use crate::initialize::Grid;
use crate::layout_graph::{
    LayoutGraph,
    source_views::{
        CloneError, GraphArena, SplitError, SplitOptions, ViewId,
        sizeless_optimizer::SourceSizelessOptimizer,
    },
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::sizeless::source::place_nodes_orthogonally;
use crate::source_engine::{
    SourceStartup,
    pipeline::{MAX_TRANSACTION_WORK, Stage},
    placement_hierarchy::{PlacementStep, VisitError, visit_child_views},
    placement_scope::{LocalMaintenance, PreparedPlacementScope, install_sized_positions},
};
use crate::{Error, Graph, Point};

struct MeasuredLocalComponent {
    view: ViewId,
    optimizer: SourceSizelessOptimizer,
    prepared: PreparedPlacementScope,
    initialized: (Grid, bool),
}

/// Public diagnostic preparation for root-level placement before the source
/// pipeline has supplied container-specific processing. Views are split using
/// the same arena operation as the eventual placement stage.
fn measured_root_scopes(
    input: &Graph,
    seed: i64,
) -> Result<(GraphArena, Vec<MeasuredLocalComponent>, WorkGuard<'static>), Error> {
    let authored = GraphArena::from_layout_graph(LayoutGraph::translate(input)?);
    let arena = authored
        .clone_source_view(authored.root(), Some(Cancellation::None))
        .map_err(CloneError::into_layout_error)?;
    let mut pipeline = SourceStartup::new(arena, seed);
    pipeline.run_through(Stage::PreprocessTrees)?;
    let mut arena = pipeline.arena;
    let root = arena.root();
    let mut guard = WorkGuard::new(Cancellation::None, "PlaceNodes", MAX_TRANSACTION_WORK)
        .map_err(WorkError::into_layout_error)?;
    let (views, _) = arena
        .split_subgraphs_tracked(
            root,
            SplitOptions {
                include_containers: false,
                include_nears: true,
                traverse_trees: true,
            },
            &mut guard,
        )
        .map_err(SplitError::into_layout_error)?;
    let scopes = views
        .into_iter()
        .map(|view| {
            arena.compute_cell_size(view);
            arena.set_node_owners(view, view);
            let scope = PreparedPlacementScope::from_view(&arena, view, None, Some(input))?;
            let (grid, by_graph_distance) =
                scope.initialize_arena(&mut arena, view, seed, Cancellation::None)?;
            let optimizer = SourceSizelessOptimizer::new(&arena, view, Cancellation::None)
                .map_err(|error| error.into_layout_error())?;
            let scope = PreparedPlacementScope::from_view(&arena, view, None, Some(input))?;
            Ok(MeasuredLocalComponent {
                view,
                optimizer,
                prepared: scope,
                initialized: (grid, by_graph_distance),
            })
        })
        .collect::<Result<_, Error>>()?;
    Ok((arena, scopes, guard))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommonUncleScope {
    container: Option<i64>,
    groups: Vec<(i64, Vec<i64>)>,
}

/// Captures ordered common-uncle groups as supplied to local orthogonal placement.
///
/// # Errors
/// Returns invalid measurements or incompatible source scope ownership.
pub fn common_uncle_scope_checkpoints(input: &Graph) -> Result<impl Serialize, Error> {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(input)?);
    let root = arena.root();
    let mut scopes = Vec::new();
    visit_child_views(
        &mut arena,
        root,
        Cancellation::None,
        |_, _, _| {},
        |arena, scope, step| {
            if let PlacementStep::Local {
                view,
                place_orthogonally: true,
                ..
            } = step
            {
                let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
                let mut groups: Vec<_> = arena
                    .view(view)
                    .nodes
                    .iter()
                    .filter_map(|&node| {
                        let members = arena.common_uncle_siblings(view, node)?;
                        Some((id(node), members.iter().copied().map(id).collect()))
                    })
                    .collect();
                groups.sort_unstable_by_key(|(node, _)| *node);
                scopes.push(CommonUncleScope {
                    container: scope.root.map(id),
                    groups,
                });
            }
            Ok(())
        },
    )
    .map_err(VisitError::into_layout_error)?;
    scopes.retain(|scope| !scope.groups.is_empty());
    scopes.sort_unstable_by_key(|scope| scope.container);
    Ok(scopes)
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

/// Captures local source phase boundaries using real Ferrigura measurements.
///
/// # Errors
/// Returns a translation, prescale, or local placement error.
pub fn orthogonal_checkpoints_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<serde_json::Value>, Error> {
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
                measured_root_scopes(&fixture.graph, 1).unwrap();
            assert_eq!(scopes.len(), 1);
            let component = scopes.pop().unwrap();
            let cancel = Cell::new(false);
            let poll = || cancel.get().then_some(CancelReason::Cancelled);
            let mut steps = 0;
            let idle = component.optimizer.idle();
            let mut maintenance =
                LocalMaintenance::new(component.view, None, &[], component.optimizer);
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
