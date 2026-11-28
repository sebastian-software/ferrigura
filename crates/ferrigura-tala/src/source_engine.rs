// SPDX-License-Identifier: MPL-2.0

//! The source-ordered TALA engine and its parity checkpoints.

use serde::Serialize;

use crate::layout_graph::{
    LayoutGraph, Shape,
    source_views::{GraphArena, ViewId},
};
use crate::limits::{Cancellation, WorkGuard};
use crate::{Error, Graph, Point};

pub mod child_order;
mod pipeline;
pub(crate) mod placement_scope;
mod preprocess;
pub use preprocess::DecorationScenario;
mod prescale;

/// Observes the measured graph immediately after the first Go pipeline stage.
///
/// # Errors
/// Returns the same errors as measured graph translation.
pub fn prescale_checkpoint(input: &Graph) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(input)?;
    let mut measured = MeasuredPrescale(GraphArena::from_layout_graph(translated));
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
        None,
    )
    .map_err(|failure| match failure {
        pipeline::Failure::Transaction(error) | pipeline::Failure::Cancelled { error, .. } => {
            error.into_layout_error()
        }
        pipeline::Failure::Stage(error) => error,
        pipeline::Failure::Dimensions { .. } => Error::WorkLimit,
    })?;
    Ok(measured.0.ordered_graph)
}

/// Names the pinned pipeline stages in execution order, including repeated stages.
pub fn stage_order() -> impl Serialize {
    pipeline::stage_plan(None)
}

/// Freshly translated Mermaid measurements contain no clusters, positions, or routes.
struct MeasuredPrescale(GraphArena);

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
        let root = self.0.root();
        apply_prescale(&mut self.0, root);
        Ok(())
    }

    fn bounding_box(&self) -> Option<[Point; 2]> {
        None
    }

    fn used_directed_split_join(&self) -> bool {
        false
    }
}

fn apply_prescale(arena: &mut GraphArena, view: ViewId) {
    for index in 0..arena.view(view).nodes.len() {
        let slot = arena.view(view).nodes[index];
        let node = &mut arena.ordered_graph.nodes[slot];
        let body = prescale::Node {
            width: &mut node.width,
            height: &mut node.height,
            aspect_ratio_one: node.shape == Shape::Circle,
            table_or_class: node.shape == Shape::Table,
            has_fixed_geometry: node.fixed_top_left.is_some()
                || node.desired_width.is_some()
                || node.desired_height.is_some(),
            font_size: &mut arena.node_state[slot].font_size,
            label: node.label.as_mut(),
        };
        let adjacent = node.incident_edges.iter().map(|&edge_slot| {
            let edge = &arena.ordered_graph.edges[edge_slot];
            if edge.from == slot {
                edge.to
            } else {
                edge.from
            }
        });
        body.apply(slot, adjacent);
    }
}

/// Runs caption initialization and node-spacing updates from the Go Prepare stage.
/// # Errors
/// Rejects unrecognized source shape kinds.
pub fn prepare_decorations_checkpoints(
    inputs: Vec<DecorationScenario>,
) -> Result<Vec<impl Serialize>, Error> {
    inputs.into_iter().map(DecorationScenario::run).collect()
}
