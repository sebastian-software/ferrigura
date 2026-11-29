// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, direction_agreement.go.

use std::collections::HashSet;

use super::{Cancellation, Error, GraphArena, MAX_EDGES, ViewId, WorkError, WorkGuard};
use crate::layout_graph::Direction;
use crate::source_engine::container_direct::directed_endpoints;

#[derive(Debug, Default, Eq, PartialEq, serde::Serialize)]
pub(super) struct Agreement {
    pub(super) distinct: i32,
    pub(super) all: i32,
}

pub(super) fn measure(
    arena: &GraphArena,
    view: ViewId,
    cancellation: Cancellation<'_>,
) -> Result<Agreement, Error> {
    let mut score = Agreement::default();
    let edges = &arena.view(view).edges;
    if arena.directions(view).is_empty() || edges.len() < 3 {
        return Ok(score);
    }
    let mut guard = WorkGuard::new(cancellation, "DirectionAgreement", MAX_EDGES as i64)
        .map_err(WorkError::into_layout_error)?;
    let mut seen = HashSet::new();
    for &slot in edges {
        guard.step().map_err(WorkError::into_layout_error)?;
        let Some([from, to]) = directed_endpoints(&arena.ordered_graph.edges[slot]) else {
            continue;
        };
        let parent = arena.ordered_graph.nodes[from].parent;
        if super::ports::invisible(arena, slot)
            || from == to
            || parent != arena.ordered_graph.nodes[to].parent
        {
            continue;
        }
        let Some(direction) = arena.direction(view, parent) else {
            continue;
        };
        let first = center(arena, from, direction)?;
        let last = center(arena, to, direction)?;
        let mut vote = i32::from(last > first) - i32::from(last < first);
        if matches!(direction, Direction::Left | Direction::Top) {
            vote = -vote;
        }
        score.all += vote;
        if seen.insert([from, to]) {
            score.distinct += vote;
        }
    }
    guard.finish().map_err(WorkError::into_layout_error)?;
    Ok(score)
}

fn center(arena: &GraphArena, node: usize, direction: Direction) -> Result<f64, Error> {
    let node_position = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    let body = &arena.ordered_graph.nodes[node];
    let (origin, length) = match direction {
        Direction::Left | Direction::Right => (node_position.x, body.width),
        Direction::Top | Direction::Bottom => (node_position.y, body.height),
    };
    // Go fuses the multiplication by one half into the origin on ARM64.
    Ok(if cfg!(target_arch = "aarch64") {
        length.mul_add(0.5, origin)
    } else {
        origin + length / 2.0
    })
}
