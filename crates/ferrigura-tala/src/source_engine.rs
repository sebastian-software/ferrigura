// SPDX-License-Identifier: MPL-2.0

//! The source-ordered TALA engine and its parity checkpoints.

use serde::Serialize;

use crate::go_rand::GoRand;

use crate::layout_graph::{
    LayoutGraph, Shape,
    source_sequences::add_sequences,
    source_trees::preprocess_trees,
    source_views::{GraphArena, ViewId},
};
use crate::limits::{Cancellation, WorkGuard};
use crate::{Error, Graph, Point};

pub mod child_order;
mod container_padding;
pub use container_padding::{ContainerPaddingScenario, container_padding_checkpoints};
mod pipeline;
pub(crate) mod placement_hierarchy;
pub use placement_hierarchy::placement_child_views_checkpoints;
pub(crate) mod placement_scope;
pub use placement_scope::common_uncle_scope_checkpoints;
mod preprocess;
pub use preprocess::{DecorationScenario, LoopScenario};
mod prescale;
mod route_reset;

/// Observes the measured graph immediately after the first Go pipeline stage.
///
/// # Errors
/// Returns the same errors as measured graph translation.
pub fn prescale_checkpoint(input: &Graph) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(input)?;
    let mut measured = SourceStartup::new(GraphArena::from_layout_graph(translated), 0);
    measured.run_through(pipeline::Stage::Prescale)?;
    Ok(measured.arena.ordered_graph)
}

/// Names the pinned pipeline stages in execution order, including repeated stages.
pub fn stage_order() -> impl Serialize {
    pipeline::stage_plan(None)
}

/// Freshly translated Mermaid measurements contain no clusters, positions, or routes.
struct SourceStartup {
    arena: GraphArena,
    random: GoRand,
}

impl SourceStartup {
    fn new(arena: GraphArena, seed: i64) -> Self {
        Self {
            arena,
            random: GoRand::new(seed),
        }
    }

    fn run_through(&mut self, final_stage: pipeline::Stage) -> Result<(), Error> {
        let mut transactions = WorkGuard::new(
            Cancellation::None,
            "AutolayoutTransactions",
            pipeline::MAX_TRANSACTION_WORK,
        )
        .map_err(crate::limits::WorkError::into_layout_error)?;
        let stages = pipeline::stage_plan(None);
        let final_stage = stages
            .iter()
            .position(|&stage| stage == final_stage)
            .ok_or(Error::InvalidGraph)?;
        pipeline::run_stages(self, Some(&stages[..=final_stage]), &mut transactions, None).map_err(
            |failure| match failure {
                pipeline::Failure::Transaction(error)
                | pipeline::Failure::Cancelled { error, .. } => error.into_layout_error(),
                pipeline::Failure::Stage(error) => error,
                pipeline::Failure::Dimensions { .. } => Error::WorkLimit,
            },
        )
    }
}

impl pipeline::Workspace for SourceStartup {
    type Error = Error;

    fn reset_clusters(&mut self) {
        let root = self.arena.root();
        self.arena.reset_clusters(root);
    }

    fn reset_full_layout_route_state(&mut self) {
        let root = self.arena.root();
        route_reset::reset(&mut self.arena, root);
    }

    fn run_stage(
        &mut self,
        stage: pipeline::Stage,
        _transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let root = self.arena.root();
        match stage {
            pipeline::Stage::Prescale => apply_prescale(&mut self.arena, root),
            pipeline::Stage::PreprocessSequences => {
                add_sequences(&mut self.arena, root, &mut self.random, Cancellation::None)?;
            }
            pipeline::Stage::Preprocess => preprocess::apply_to_view(&mut self.arena, root),
            pipeline::Stage::PreprocessTrees => {
                preprocess_trees(&mut self.arena, root, Cancellation::None)?;
            }
            _ => return Err(Error::UnsupportedGraph),
        }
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

/// Observes the loop geometry reserved by the Go Prepare stage.
/// # Errors
/// Rejects input that cannot be translated or has an incomplete position table.
pub fn prepare_loop_checkpoints(inputs: Vec<LoopScenario>) -> Result<Vec<impl Serialize>, Error> {
    inputs.into_iter().map(LoopScenario::run).collect()
}
