// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{node_placement,stages}.go.

use super::container_direct::{
    OrientationContext, OrientationTrial, direct_component,
    quarter_turn::{InteriorScope, orient_source_interior},
};
use super::placement_hierarchy::{PlacementStep, VisitError, visit_child_views};
use super::placement_scope::{
    LocalMaintenance, OptimizationCounts, OptimizationOptions, PreparedPlacementScope,
    finish_sized_positions,
};
use crate::layout_graph::source_views::{GraphArena, SourceSizelessOptimizer, ViewId};
use crate::limits::{Cancellation, WorkGuard};
use crate::sizeless::source::place_nodes_orthogonally;
use crate::{Error, Point};

pub(super) mod quiet_proof;

#[cfg(test)]
mod ownership;

pub(super) fn place(
    arena: &mut GraphArena,
    source: ViewId,
    seed: i64,
    trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'_>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    place_with_optimization(arena, source, seed, trial, cancellation, work, None)
}

fn place_with_optimization(
    arena: &mut GraphArena,
    source: ViewId,
    seed: i64,
    mut trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'_>,
    work: &mut WorkGuard<'_>,
    mut optimization: Option<(OptimizationOptions, &mut OptimizationCounts)>,
) -> Result<(), Error> {
    let mut orientation = None;
    visit_child_views(
        arena,
        source,
        cancellation,
        |_, _, _| {},
        |arena, scope, phase| {
            #[cfg(test)]
            ownership::observe_owner(arena);
            match phase {
                PlacementStep::Begin => {
                    orientation = Some(OrientationContext::preflight(arena, source, cancellation)?);
                }
                PlacementStep::Single { node } => {
                    arena.node_state[node].top_left = Some(
                        arena.ordered_graph.nodes[node]
                            .fixed_top_left
                            .unwrap_or(Point { x: 0.0, y: 0.0 }),
                    );
                    arena.sync_nested_geometry(scope.source)?;
                    arena.place_source_trees(scope.source, scope.root, cancellation)?;
                    direct(
                        arena,
                        scope.source,
                        scope.root,
                        trial.as_deref_mut(),
                        cancellation,
                    )?;
                }
                PlacementStep::Local {
                    view,
                    abductions,
                    place_orthogonally,
                } => {
                    if place_orthogonally {
                        let prepared =
                            PreparedPlacementScope::from_view(arena, view, scope.root, None)?;
                        let initialized =
                            prepared.initialize_arena(arena, view, seed, cancellation)?;
                        let optimizer = SourceSizelessOptimizer::new(arena, view, cancellation)
                            .map_err(|error| error.into_layout_error())?;
                        let idle = optimizer.idle()
                            && optimization
                                .as_ref()
                                .is_none_or(|(options, _)| options.skip_idle);
                        let prepared =
                            PreparedPlacementScope::from_view(arena, view, scope.root, None)?;
                        let mut maintenance =
                            LocalMaintenance::new(view, scope.root, abductions, optimizer);
                        if let Some((options, _)) = &optimization {
                            maintenance = maintenance.with_optimization(*options);
                        }
                        let positions = place_nodes_orthogonally(
                            prepared.orthogonal(scope.ancestor_obstacles),
                            initialized,
                            idle,
                            seed,
                            cancellation,
                            |operation| maintenance.apply(arena, operation, cancellation, work),
                            |_| {},
                        );
                        if let Some((_, counts)) = &mut optimization {
                            maintenance.record_optimization(counts);
                        }
                        finish_sized_positions(arena, view, &positions?)?;
                        for index in 0..arena.view(view).nodes.len() {
                            let node = arena.view(view).nodes[index];
                            if let Some(&cluster) = arena.clusters(view).get(&node) {
                                arena.optimize_cluster_flip(cluster, cancellation, work)?;
                            }
                        }
                    }
                    arena.place_source_trees(view, scope.root, cancellation)?;
                    reconnect_parent_trees(arena, scope.source, view)?;
                }
                PlacementStep::Direct { view, .. } => {
                    direct(arena, view, scope.root, trial.as_deref_mut(), cancellation)?;
                    if arena
                        .view(view)
                        .nodes
                        .iter()
                        .any(|&node| arena.node_state[node].top_left.is_none())
                    {
                        return Err(Error::InvalidGraph);
                    }
                }
                PlacementStep::Pack { components } => {
                    let combined = arena.combine_subgraphs(
                        scope.source,
                        components,
                        scope.ancestor_obstacles,
                        cancellation,
                    )?;
                    orient_source_interior(
                        arena,
                        InteriorScope {
                            view: combined,
                            root: scope.root,
                            has_ancestor_obstacles: !scope.ancestor_obstacles.is_empty(),
                            orientation: orientation.ok_or(Error::InvalidGraph)?,
                        },
                        trial.as_deref_mut(),
                        cancellation,
                        work,
                        None,
                    )?;
                    if let Some(root) = scope.root {
                        let padding = arena.container_padding(scope.source, Some(root), false);
                        arena.fit_to_graph(root, combined, padding)?;
                        if let Some(cluster) = arena.node_state[root].cluster {
                            arena.resize_cluster_geometry(cluster)?;
                        }
                    }
                }
            }
            Ok(())
        },
    )
    .map_err(VisitError::into_layout_error)
}

fn direct(
    arena: &mut GraphArena,
    view: ViewId,
    container: Option<usize>,
    trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    direct_component(
        arena,
        view,
        container,
        trial,
        cancellation,
        |arena, node| arena.position_container_children(node, true),
    )
}

fn reconnect_parent_trees(
    arena: &mut GraphArena,
    source: ViewId,
    component: ViewId,
) -> Result<(), Error> {
    for index in 0..arena.view(component).nodes.len() {
        let sentinel = arena.view(component).nodes[index];
        let Some(roots) = arena.trees(source).get(&Some(sentinel)).cloned() else {
            continue;
        };
        for root in roots {
            let mut descendants = vec![root];
            let mut index = 0;
            while let Some(&current) = descendants.get(index) {
                descendants.extend_from_slice(&arena.tree_records[current.0].children);
                index += 1;
            }
            for tree in descendants.into_iter().skip(1).chain([root]) {
                let record = &arena.tree_records[tree.0];
                let node = record.node;
                let edge = record.sentinel_edge.ok_or(Error::InvalidGraph)?;
                arena.view_mut(source).nodes.push(node);
                arena.node_state[node].graph = Some(source);
                if !arena.view(source).edges.contains(&edge) {
                    arena.view_mut(source).edges.push(edge);
                }
            }
        }
    }
    Ok(())
}
