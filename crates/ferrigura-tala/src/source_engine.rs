// SPDX-License-Identifier: MPL-2.0

//! The source-ordered TALA engine and its parity checkpoints.

use serde::Serialize;

use crate::layout_graph::{LayoutGraph, Shape};
use crate::{Error, Graph};

mod prescale;

/// Observes the measured graph immediately after the first Go pipeline stage.
///
/// # Errors
/// Returns the same errors as measured graph translation.
pub fn prescale_checkpoint(input: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(input)?;
    for (index, node) in graph.nodes.iter_mut().enumerate() {
        let mut font_size = None;
        let body = prescale::Node {
            width: &mut node.width,
            height: &mut node.height,
            aspect_ratio_one: node.shape == Shape::Circle,
            table_or_class: node.shape == Shape::Table,
            has_fixed_geometry: node.fixed_top_left.is_some()
                || node.desired_width.is_some()
                || node.desired_height.is_some(),
            font_size: &mut font_size,
            label: node.label.as_mut(),
        };
        let adjacent = node.incident_edges.iter().map(|&slot| {
            let edge = &graph.edges[slot];
            if edge.from == index {
                edge.to
            } else {
                edge.from
            }
        });
        body.apply(index, adjacent);
    }
    Ok(graph)
}
