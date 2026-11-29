// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, placement_axes.go.

use std::collections::HashMap;

use super::{Error, GraphArena, SIDE_EDGE_SPACING, WorkError, WorkGuard};
use crate::Point;
use crate::layout_graph::geometry::go_min;

const FACE_EPSILON: f64 = 1e-6;
const CLEARANCE_EPSILON: f64 = 1e-8;

pub(super) fn adjacent(arena: &GraphArena, node: usize, edge: usize) -> usize {
    let edge = &arena.ordered_graph.edges[edge];
    if edge.from == node {
        edge.to
    } else {
        edge.from
    }
}

pub(super) fn invisible(arena: &GraphArena, edge: usize) -> bool {
    arena
        .sequence_edge_facts
        .get(&edge)
        .is_some_and(|facts| facts.invisible)
}

fn route_ports(arena: &GraphArena, edge: usize) -> Option<[Point; 2]> {
    let [source, .., target] = arena.edge_routes.get(&edge)?.as_slice() else {
        return None;
    };
    Some([*source, *target])
}

pub(super) fn parallel_gap(arena: &GraphArena, node: usize, free_faces_only: bool) -> Option<f64> {
    let record = &arena.ordered_graph.nodes[node];
    if record.incident_edges.len() < 2 {
        return None;
    }
    let peer = adjacent(arena, node, record.incident_edges[0]);
    let origin = arena.node_state[node].top_left?;
    let mut faces = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for &slot in &record.incident_edges {
        let edge = &arena.ordered_graph.edges[slot];
        if invisible(arena, slot) || edge.from == edge.to || adjacent(arena, node, slot) != peer {
            return None;
        }
        let ends = route_ports(arena, slot)?;
        let p = ends[usize::from(edge.to == node)];
        if !free_faces_only || record.desired_width.is_some() {
            if (p.x - origin.x).abs() < FACE_EPSILON {
                faces[0].push(p.y);
            } else if (p.x - (origin.x + record.width)).abs() < FACE_EPSILON {
                faces[1].push(p.y);
            }
        }
        if !free_faces_only || record.desired_height.is_some() {
            if (p.y - origin.y).abs() < FACE_EPSILON {
                faces[2].push(p.x);
            } else if (p.y - (origin.y + record.height)).abs() < FACE_EPSILON {
                faces[3].push(p.x);
            }
        }
    }
    let mut gap = SIDE_EDGE_SPACING;
    for mut coordinates in faces {
        coordinates.sort_unstable_by(|a, b| a.partial_cmp(b).expect("finite routed point"));
        for pair in coordinates.windows(2) {
            gap = go_min(gap, pair[1] - pair[0]);
        }
    }
    Some(gap)
}

pub(super) fn preserves_clearance(
    before: &GraphArena,
    old_node: usize,
    after: &GraphArena,
    new_node: usize,
    guard: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let old = &before.ordered_graph.nodes[old_node].incident_edges;
    let new = &after.ordered_graph.nodes[new_node].incident_edges;
    guard
        .add((old.len() + new.len()) as i64)
        .map_err(WorkError::into_layout_error)?;
    let prior = old
        .iter()
        .map(|&slot| (before.ordered_graph.edges[slot].id, slot))
        .collect::<HashMap<_, _>>();
    let mut ends = Vec::with_capacity(new.len());
    for &slot in new {
        if invisible(after, slot) {
            continue;
        }
        let record = &after.ordered_graph.edges[slot];
        let Some(before) = prior
            .get(&record.id)
            .and_then(|&old| route_ports(before, old))
        else {
            return Ok(false);
        };
        let Some(current) = route_ports(after, slot) else {
            return Ok(false);
        };
        if record.from == new_node {
            ends.push([before[0], current[0]]);
        }
        if record.to == new_node {
            ends.push([before[1], current[1]]);
        }
    }
    let mut order = (0..ends.len()).collect::<Vec<_>>();
    crate::go_sort::sort(&mut order, |a, b| ends[a][1].x < ends[b][1].x);
    for (index, &a) in order.iter().enumerate() {
        for &b in &order[index + 1..] {
            let dx = ends[b][1].x - ends[a][1].x;
            if dx >= SIDE_EDGE_SPACING {
                break;
            }
            guard.step().map_err(WorkError::into_layout_error)?;
            let dy = ends[b][1].y - ends[a][1].y;
            let next = squared(dx, dy);
            if next >= SIDE_EDGE_SPACING * SIDE_EDGE_SPACING {
                continue;
            }
            let old_dx = ends[b][0].x - ends[a][0].x;
            let old_dy = ends[b][0].y - ends[a][0].y;
            if next + CLEARANCE_EPSILON < squared(old_dx, old_dy) {
                return Ok(false);
            }
        }
    }
    guard.finish().map_err(WorkError::into_layout_error)?;
    Ok(true)
}

fn squared(x: f64, y: f64) -> f64 {
    // Go fuses the second product on ARM64.
    if cfg!(target_arch = "aarch64") {
        y.mul_add(y, x * x)
    } else {
        x * x + y * y
    }
}
