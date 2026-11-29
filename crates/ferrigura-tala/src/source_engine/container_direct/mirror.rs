// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{direct,types}.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{OrientationTrial, direct_axes, horizontal, opposite};
use crate::layout_graph::{
    Direction, MAX_NODES,
    source_views::{GraphArena, TreeId, ViewId},
};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};
use crate::{Error, Point};

pub(crate) fn direct_component(
    arena: &mut GraphArena,
    view: ViewId,
    container: Option<usize>,
    trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'_>,
    position_children: impl FnMut(&mut GraphArena, usize) -> Result<(), Error>,
) -> Result<(), Error> {
    let axes = direct_axes(arena, view, container, trial, cancellation)?;
    if axes == [false; 2] {
        return Ok(());
    }
    mirror_axes(arena, view, axes, cancellation, position_children)
}

pub(super) fn mirror_axes(
    arena: &mut GraphArena,
    view: ViewId,
    axes: [bool; 2],
    cancellation: Cancellation<'_>,
    mut position_children: impl FnMut(&mut GraphArena, usize) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut work = guard(cancellation, "MirrorAxesReachability")?;
    let mut visited = HashSet::new();
    let mut containers = HashSet::new();
    for &node in &arena.view(view).nodes {
        if !visited.contains(&node) {
            for current in arena.reachable_for_mirror(node, &mut work)? {
                visited.insert(current);
                containers.insert(arena.ordered_graph.nodes[current].parent);
            }
        }
    }
    finish(&work)?;
    let before = Positions::capture(arena, view, cancellation)?;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut mirrored = HashSet::new();
        for index in 0..arena.view(view).nodes.len() {
            let node = arena.view(view).nodes[index];
            if !mirrored.contains(&node) {
                for node in mirror_postorder(arena, node) {
                    work.step().map_err(WorkError::into_layout_error)?;
                    if mirrored.contains(&node) {
                        continue;
                    }
                    if containers.contains(&arena.owning_container(node)) {
                        mirror(arena, node, axes)?;
                        mirrored.insert(node);
                        finish(&work)?;
                        if let Some(&tree) =
                            arena.node_to_tree(view).and_then(|tree| tree.get(&node))
                            && let Some(direction) = arena.tree_records[tree.0].orientation
                            && axes[usize::from(!horizontal(direction))]
                        {
                            arena.tree_records[tree.0].orientation = Some(opposite(direction));
                            finish(&work)?;
                        }
                    }
                    position_children(arena, node)?;
                    finish(&work)?;
                }
            }
        }
        finish(&work)
    }));
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => {
            before.restore(arena);
            Err(error)
        }
        Err(payload) => {
            before.restore(arena);
            resume_unwind(payload)
        }
    }
}

fn mirror(arena: &mut GraphArena, node: usize, [x, y]: [bool; 2]) -> Result<(), Error> {
    let body = &arena.ordered_graph.nodes[node];
    let state = &mut arena.node_state[node];
    let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
    let point = state.top_left.as_mut().ok_or(Error::InvalidGraph)?;
    if x {
        point.x = -point.x - body.width + left - right;
    }
    if y {
        point.y = -point.y - body.height + top - bottom;
    }
    Ok(())
}

fn mirror_postorder(arena: &GraphArena, start: usize) -> Vec<usize> {
    let mut result = Vec::new();
    let mut pending = vec![(start, false)];
    while let Some((node, added)) = pending.pop() {
        if added {
            result.push(node);
            continue;
        }
        pending.push((node, true));
        let state = &arena.node_state[node];
        if let Some(view) = state.graph {
            let members = if state.is_cluster_vessel {
                arena
                    .clusters(view)
                    .get(&node)
                    .map(|id| &arena.cluster_records[id.0].nodes)
            } else {
                arena
                    .sequences(view)
                    .get(&node)
                    .map(|id| &arena.sequence_records[id.0].nodes)
            };
            if let Some(members) = members {
                pending.extend(members.iter().rev().map(|&child| (child, false)));
            }
            if state.is_container
                && let Some(children) = arena.containers(view).get(&Some(node))
            {
                pending.extend(children.iter().rev().map(|&child| (child, false)));
            }
        }
    }
    result
}

struct Positions {
    nodes: Vec<(usize, Option<Point>)>,
    trees: Vec<(TreeId, Option<Direction>)>,
}

impl Positions {
    fn capture(
        arena: &GraphArena,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let mut work = guard(cancellation, "MirrorAxes")?;
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        let mut nodes = Vec::new();
        let mut enqueue =
            |node: usize, owner: Option<ViewId>, pending: &mut Vec<_>, work: &mut WorkGuard<'_>| {
                if seen.insert(node) {
                    if nodes.len() == MAX_NODES {
                        return Err(Error::WorkLimit);
                    }
                    work.step().map_err(WorkError::into_layout_error)?;
                    nodes.push((node, arena.node_state[node].top_left));
                    pending.push((node, owner));
                }
                Ok(())
            };
        for &node in &arena.view(view).nodes {
            enqueue(node, arena.node_state[node].graph, &mut pending, &mut work)?;
        }
        for index in 0.. {
            let Some(&(node, owner)) = pending.get(index) else {
                break;
            };
            let Some(owner) = owner else {
                continue;
            };
            let state = &arena.node_state[node];
            if state.is_container {
                for &child in arena
                    .containers(owner)
                    .get(&Some(node))
                    .into_iter()
                    .flatten()
                {
                    enqueue(child, Some(owner), &mut pending, &mut work)?;
                }
            }
            if state.is_cluster_vessel
                && let Some(id) = arena.clusters(owner).get(&node)
            {
                for &child in &arena.cluster_records[id.0].nodes {
                    enqueue(child, Some(owner), &mut pending, &mut work)?;
                }
            }
            if let Some(id) = arena.sequences(owner).get(&node) {
                for &child in &arena.sequence_records[id.0].nodes {
                    enqueue(child, Some(owner), &mut pending, &mut work)?;
                }
            }
        }
        finish(&work)?;
        let trees = if let Some(index) = arena.node_to_tree(view) {
            nodes
                .iter()
                .filter_map(|(node, _)| {
                    index
                        .get(node)
                        .map(|&id| (id, arena.tree_records[id.0].orientation))
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(Self { nodes, trees })
    }

    fn restore(self, arena: &mut GraphArena) {
        for (node, position) in self.nodes {
            arena.node_state[node].top_left = position;
        }
        for (tree, orientation) in self.trees {
            arena.tree_records[tree.0].orientation = orientation;
        }
    }
}

fn guard<'a>(cancellation: Cancellation<'a>, label: &'static str) -> Result<WorkGuard<'a>, Error> {
    WorkGuard::new(cancellation, label, MAX_ENGINE_WORK_UNITS).map_err(WorkError::into_layout_error)
}

fn finish(work: &WorkGuard<'_>) -> Result<(), Error> {
    work.finish().map_err(WorkError::into_layout_error)
}
