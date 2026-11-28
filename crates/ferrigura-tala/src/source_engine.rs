// SPDX-License-Identifier: MPL-2.0

//! The source-ordered TALA engine and its parity checkpoints.

use serde::Serialize;

use crate::layout_graph::{LayoutGraph, Shape};
use crate::limits::{Cancellation, WorkGuard};
use crate::{Error, Graph, Point};

mod pipeline;
mod prescale;

/// Observes the measured graph immediately after the first Go pipeline stage.
///
/// # Errors
/// Returns the same errors as measured graph translation.
pub fn prescale_checkpoint(input: &Graph) -> Result<impl Serialize, Error> {
    let mut measured = MeasuredPrescale(LayoutGraph::translate(input)?);
    let mut transactions = WorkGuard::new(
        Cancellation::None,
        "AutolayoutTransactions",
        pipeline::MAX_TRANSACTION_WORK,
    )
    .map_err(crate::limits::WorkError::into_layout_error)?;
    pipeline::run_stages(
        &mut measured,
        Some(&pipeline::stage_plan(None)[..1]),
        &mut transactions,
    )
    .map_err(|failure| match failure {
        pipeline::Failure::Transaction(error) | pipeline::Failure::Cancelled { error, .. } => {
            error.into_layout_error()
        }
        pipeline::Failure::Stage(error) => error,
        pipeline::Failure::Dimensions { .. } => Error::WorkLimit,
    })?;
    Ok(measured.0)
}

/// Names the pinned pipeline stages in execution order, including repeated stages.
pub fn stage_order() -> impl Serialize {
    pipeline::stage_plan(None)
}

/// Freshly translated Mermaid measurements contain no clusters, positions, or routes.
struct MeasuredPrescale(LayoutGraph);

impl pipeline::Workspace for MeasuredPrescale {
    type Error = Error;

    fn reset_clusters(&mut self) {}

    fn reset_full_layout_route_state(&mut self) {}

    fn run_stage(
        &mut self,
        stage: pipeline::Stage,
        _transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        if stage != pipeline::Stage::Prescale {
            return Err(Error::UnsupportedGraph);
        }
        apply_prescale(&mut self.0);
        Ok(())
    }

    fn bounding_box(&self) -> Option<[Point; 2]> {
        None
    }

    fn used_directed_split_join(&self) -> bool {
        false
    }
}

fn apply_prescale(graph: &mut LayoutGraph) {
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
}
