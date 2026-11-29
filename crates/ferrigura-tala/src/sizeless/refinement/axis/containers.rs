// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/graph.go and internal/layoutgraph/graph.go.

use std::cell::Cell;

use super::{Bounds, CONNECTED_NODE_GAP};
use crate::NodeGeometry;
use crate::context::{Cancellation, Cancelled};
use crate::placement_cost::poll::ScoringPoll;

const CENTER_PORT_MULTIPLIER: f64 = 0.04287499999999999;

/// The effective parent of an eligible container, including the root scope.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ContainerScope(pub(super) Option<usize>);

pub(super) fn container_alignment_cost<E>(
    bodies: &[NodeGeometry],
    order: &[usize],
    scope: impl Fn(usize) -> Option<ContainerScope>,
    mut non_center_port_cost: impl FnMut() -> Result<f64, E>,
    cancellation: Cancellation<'_>,
    map_cancellation: impl Fn(Cancelled) -> E,
) -> Result<f64, E> {
    let poll = ScoringPoll::new(cancellation).map_err(&map_cancellation)?;
    let mut total = 0.0;
    for (position, &first) in order.iter().take(order.len().saturating_sub(1)).enumerate() {
        poll.at(position).map_err(&map_cancellation)?;
        let Some(parent) = scope(first) else { continue };
        for (offset, &second) in order[position + 1..].iter().enumerate() {
            poll.at(offset).map_err(&map_cancellation)?;
            if scope(second) != Some(parent) {
                continue;
            }
            let (a, b) = (&bodies[first], &bodies[second]);
            if a.width == b.width && a.height == b.height && a.x != b.x && a.y != b.y {
                total += non_center_port_cost()?;
            }
        }
    }
    poll.check().map_err(map_cancellation)?;
    Ok(total)
}

pub(super) fn non_center_port_cost(
    bodies: &[NodeGeometry],
    edges: &[[usize; 2]],
    is_container: impl Fn(usize) -> bool,
    cached: &Cell<f64>,
) -> f64 {
    let previous = cached.get();
    if previous != 0.0 || edges.is_empty() {
        return previous;
    }
    let max_distance = edges
        .iter()
        .map(|&[from, to]| Bounds::from(&bodies[from]).distance_to(Bounds::from(&bodies[to])))
        .fold(CONNECTED_NODE_GAP, f64::max);
    let mut cost = CENTER_PORT_MULTIPLIER
        * f64::from(u32::try_from(edges.len()).expect("validated edge count"))
        * max_distance;
    let min_dimension = bodies
        .iter()
        .enumerate()
        .filter(|(index, _)| !is_container(*index))
        .map(|(_, body)| body.width.min(body.height))
        .fold(f64::INFINITY, f64::min);
    if min_dimension.is_finite() {
        cost = cost.max(min_dimension / 3.0);
    }
    cached.set(cost);
    cost
}

#[cfg(test)]
mod tests;
