// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go.

use crate::invariant::Violation;
use crate::layout_graph::source_views::{GraphArena, ViewId};

pub(super) fn validate_placed_nodes(
    graph: &GraphArena,
    view: ViewId,
    container: Option<usize>,
) -> Result<(), Violation> {
    for &node in &graph.view(view).nodes {
        if graph.node_state[node].top_left.is_none() {
            let id = graph.ordered_graph.nodes[node].id;
            let container = container.map_or(0, |node| graph.ordered_graph.nodes[node].id);
            return Err(Violation::formatted(format_args!(
                "node {id} was not placed under container {container}"
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_grid_alignment(graph: &GraphArena, view: ViewId) -> Result<(), Violation> {
    let cell = validate_cell_size(graph, view)?;
    for &node in &graph.view(view).nodes {
        let record = &graph.ordered_graph.nodes[node];
        if record.fixed_top_left.is_some() {
            continue;
        }
        let id = record.id;
        let point = graph.node_state[node]
            .top_left
            .ok_or_else(|| Violation::formatted(format_args!("node {id} has no position")))?;
        if point.x % cell != 0.0 || point.y % cell != 0.0 {
            return Err(Violation::formatted(format_args!(
                "node {id} at ({}, {}) is not aligned to cell size {cell}",
                point.x, point.y
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_cell_size(graph: &GraphArena, view: ViewId) -> Result<f64, Violation> {
    let cell = graph.view(view).cell_size;
    if cell < 1.0 || !cell.is_finite() || cell.fract() != 0.0 {
        return Err(Violation::formatted(format_args!(
            "invalid cell size {cell}"
        )));
    }
    Ok(cell)
}

#[cfg(test)]
mod tests;
