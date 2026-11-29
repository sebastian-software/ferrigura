// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go (defaultPipelineStages, runAllStages).

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::Point;
use crate::limits::{WorkError, WorkGuard};

pub(super) const MAX_TRANSACTION_WORK: i64 = 1_000_000_000;
pub(super) const MAX_GRAPH_SIZE: f64 = 30_000.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(super) enum Stage {
    Prescale,
    PreprocessSequences,
    Preprocess,
    PreprocessTrees,
    PreprocessHierarchies,
    PreprocessClusters,
    PreprocessHubs,
    NodePlacement,
    SwapStuff,
    Transpose,
    AlignAxes,
    GapNormalization,
    OptimizeClusters,
    BalanceSymmetry,
    Equidistance,
    BinPack,
    CleanupStuff,
    Rescale,
    EdgeRouting,
    Crosshatch,
    Dejitter,
    SimplifyEdgeRoutes,
    SwapEdgePorts,
    StraightEdgesFallback,
    BalanceEdgeSegments,
    FixClusterEdgeBranching,
    TraceEdgesToShapeBorder,
    ReorderDuplicates,
    PlaceLabels,
    NudgeEdgeChannels,
    ShortcutEdgeRoutes,
    Normalize,
}

static DEFAULT_STAGES: &[Stage] = &[
    Stage::Prescale,
    Stage::PreprocessSequences,
    Stage::Preprocess,
    Stage::PreprocessTrees,
    Stage::PreprocessHierarchies,
    Stage::PreprocessClusters,
    Stage::PreprocessHubs,
    Stage::NodePlacement,
    Stage::SwapStuff,
    Stage::Transpose,
    Stage::AlignAxes,
    Stage::GapNormalization,
    Stage::AlignAxes,
    Stage::OptimizeClusters,
    Stage::AlignAxes,
    Stage::BalanceSymmetry,
    Stage::Equidistance,
    Stage::AlignAxes,
    Stage::BinPack,
    Stage::CleanupStuff,
    Stage::Rescale,
    Stage::EdgeRouting,
    Stage::Crosshatch,
    Stage::Dejitter,
    Stage::EdgeRouting,
    Stage::SimplifyEdgeRoutes,
    Stage::SwapEdgePorts,
    Stage::StraightEdgesFallback,
    Stage::BalanceEdgeSegments,
    Stage::FixClusterEdgeBranching,
    Stage::TraceEdgesToShapeBorder,
    Stage::ReorderDuplicates,
    // The second BinPack runs after routes exist and does not avoid edges.
    Stage::BinPack,
    Stage::PlaceLabels,
    Stage::NudgeEdgeChannels,
    Stage::ShortcutEdgeRoutes,
    Stage::Normalize,
];

pub(super) fn stage_plan(override_plan: Option<&[Stage]>) -> &[Stage] {
    override_plan.unwrap_or(DEFAULT_STAGES)
}

pub(super) trait Workspace {
    type Error;

    fn reset_clusters(&mut self);
    fn reset_full_layout_route_state(&mut self);
    fn run_stage(
        &mut self,
        stage: Stage,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Self::Error>;
    fn bounding_box(&self) -> Option<[Point; 2]>;
    fn used_directed_split_join(&self) -> bool;
}

#[derive(Debug, PartialEq)]
pub(super) enum Failure<E> {
    Transaction(WorkError),
    Cancelled {
        stage: Stage,
        error: WorkError,
    },
    Stage(E),
    Dimensions {
        stage: Stage,
        width: f64,
        height: f64,
        retry_split_join: bool,
    },
}

pub(super) fn run_stages<W: Workspace>(
    workspace: &mut W,
    override_plan: Option<&[Stage]>,
    transactions: &mut WorkGuard<'_>,
    mut stage_durations: Option<&mut Vec<Duration>>,
) -> Result<(), Failure<W::Error>> {
    transactions.finish().map_err(Failure::Transaction)?;
    let stages = stage_plan(override_plan);
    if let Some(durations) = &mut stage_durations
        && durations.len() != stages.len()
    {
        **durations = vec![Duration::ZERO; stages.len()];
    }
    for (index, &stage) in stages.iter().enumerate() {
        let cancelled = |error| Failure::Cancelled { stage, error };
        transactions.check().map_err(cancelled)?;
        if index == 0 {
            workspace.reset_clusters();
            workspace.reset_full_layout_route_state();
        }
        let start = stage_durations.as_ref().map(|_| Instant::now());
        workspace
            .run_stage(stage, transactions)
            .map_err(Failure::Stage)?;
        transactions.check().map_err(cancelled)?;
        if let Some((durations, start)) = stage_durations.as_mut().zip(start) {
            durations[index] = start.elapsed();
        }

        if let Some([top_left, bottom_right]) = workspace.bounding_box() {
            let width = bottom_right.x - top_left.x;
            let height = bottom_right.y - top_left.y;
            if width > MAX_GRAPH_SIZE || height > MAX_GRAPH_SIZE {
                return Err(Failure::Dimensions {
                    stage,
                    width,
                    height,
                    retry_split_join: workspace.used_directed_split_join(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
