// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{node_placement,stages}.go.

use super::container_direct::{
    OrientationContext, direct_component,
    quarter_turn::{InteriorScope, orient_source_interior},
};
use super::placement_hierarchy::{PlacementStep, VisitError, visit_child_views};
use super::placement_scope::{
    PreparedPlacementScope, apply_sized_operation, install_sized_positions,
};
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::limits::{Cancellation, WorkGuard};
use crate::sizeless::source::place_nodes_orthogonally;
use crate::{Error, Point};

pub(super) fn place(
    arena: &mut GraphArena,
    source: ViewId,
    seed: i64,
    cancellation: Cancellation<'_>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut orientation = None;
    visit_child_views(
        arena,
        source,
        cancellation,
        |_, _, _| {},
        |arena, scope, phase| {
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
                    direct(arena, scope.source, scope.root, cancellation)?;
                }
                PlacementStep::Local {
                    view,
                    abductions,
                    place_orthogonally,
                } => {
                    if place_orthogonally {
                        if arena
                            .view(view)
                            .nodes
                            .iter()
                            .any(|&node| arena.ordered_graph.nodes[node].fixed_top_left.is_some())
                        {
                            return Err(Error::UnsupportedGraph);
                        }
                        let prepared =
                            PreparedPlacementScope::from_view(arena, view, scope.root, None)?;
                        let initialized =
                            prepared.initialize_arena(arena, view, seed, cancellation)?;
                        let mut prepared =
                            PreparedPlacementScope::from_view(arena, view, scope.root, None)?;
                        prepared.bind_frames(arena, view, abductions)?;
                        let positions = place_nodes_orthogonally(
                            prepared.orthogonal(),
                            initialized,
                            seed,
                            cancellation,
                            |operation, positions| {
                                apply_sized_operation(
                                    arena,
                                    view,
                                    operation,
                                    positions,
                                    cancellation,
                                    work,
                                )
                            },
                            |_| {},
                        )?;
                        install_sized_positions(arena, view, &positions)?;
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
                    direct(arena, view, scope.root, cancellation)?;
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
                        None,
                        cancellation,
                        work,
                        // The source transition compactor owns admission for
                        // cases that actually attempt a quarter-turn.
                        |_, _, _| Err(Error::UnsupportedGraph),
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
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    direct_component(arena, view, container, None, cancellation, |arena, node| {
        arena.position_container_children(node, true)
    })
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
