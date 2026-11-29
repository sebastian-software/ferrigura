// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use crate::limits::{CancelReason, Cancellation, WorkErrorKind};

use super::*;

#[derive(Default)]
struct TestWorkspace<'a> {
    cancel_after: Option<&'a Cell<bool>>,
    failure: Option<&'static str>,
    stage_delay: Duration,
    bounds: Option<[Point; 2]>,
    used_split_join: bool,
    events: Vec<Event>,
}

#[derive(Debug, PartialEq)]
enum Event {
    ResetClusters,
    ResetRoutes,
    Run(Stage),
}

impl Workspace for TestWorkspace<'_> {
    type Error = &'static str;

    fn reset_clusters(&mut self) {
        self.events.push(Event::ResetClusters);
    }

    fn reset_full_layout_route_state(&mut self) {
        self.events.push(Event::ResetRoutes);
    }

    fn run_stage(
        &mut self,
        stage: Stage,
        _transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Self::Error> {
        self.events.push(Event::Run(stage));
        if self.stage_delay != Duration::ZERO {
            std::thread::sleep(self.stage_delay);
        }
        if let Some(cancel) = self.cancel_after {
            cancel.set(true);
        }
        self.failure.map_or(Ok(()), Err)
    }

    fn bounding_box(&self) -> Option<[Point; 2]> {
        self.bounds
    }

    fn used_directed_split_join(&self) -> bool {
        self.used_split_join
    }
}

#[test]
fn run_all_stages_stops_after_cancellation() {
    let cancelled = Cell::new(false);
    let cancellation = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut transactions = WorkGuard::new(
        Cancellation::Signal(&cancellation),
        "AutolayoutTransactions",
        MAX_TRANSACTION_WORK,
    )
    .unwrap();
    let mut workspace = TestWorkspace {
        cancel_after: Some(&cancelled),
        ..TestWorkspace::default()
    };
    let stages = [Stage::Prescale, Stage::PreprocessSequences];
    assert_eq!(
        run_stages(&mut workspace, Some(&stages), &mut transactions, None),
        Err(Failure::Cancelled {
            stage: Stage::Prescale,
            error: WorkError {
                location: "AutolayoutTransactions",
                kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
            },
        })
    );
    assert_eq!(
        workspace.events,
        [
            Event::ResetClusters,
            Event::ResetRoutes,
            Event::Run(Stage::Prescale),
        ]
    );
}

#[test]
fn default_pipeline_stage_plan_is_shared_and_overrides_are_isolated() {
    let first = stage_plan(None);
    let second = stage_plan(None);
    assert!(std::ptr::eq(first, second));
    let source_order = "Prescale PreprocessSequences Preprocess PreprocessTrees \
        PreprocessHierarchies PreprocessClusters PreprocessHubs NodePlacement SwapStuff Transpose \
        AlignAxes GapNormalization AlignAxes OptimizeClusters AlignAxes BalanceSymmetry Equidistance \
        AlignAxes BinPack CleanupStuff Rescale EdgeRouting Crosshatch Dejitter EdgeRouting \
        SimplifyEdgeRoutes SwapEdgePorts StraightEdgesFallback BalanceEdgeSegments \
        FixClusterEdgeBranching TraceEdgesToShapeBorder ReorderDuplicates BinPack PlaceLabels \
        NudgeEdgeChannels ShortcutEdgeRoutes Normalize";
    let names: Vec<_> = first.iter().map(|stage| format!("{stage:?}")).collect();
    assert_eq!(names, source_order.split_whitespace().collect::<Vec<_>>());
    let mut overridden = first.to_vec();
    overridden[0] = Stage::Normalize;
    assert_eq!(stage_plan(Some(&overridden))[0], Stage::Normalize);
    assert_eq!(second[0], Stage::Prescale);
    assert_eq!(stage_plan(Some(&[])), &[]);

    let mut workspace = TestWorkspace::default();
    let mut transactions = WorkGuard::new(
        Cancellation::None,
        "AutolayoutTransactions",
        MAX_TRANSACTION_WORK,
    )
    .unwrap();
    assert_eq!(
        run_stages(&mut workspace, Some(&[]), &mut transactions, None),
        Ok(())
    );
    assert!(workspace.events.is_empty());
}

#[test]
fn pipeline_stage_timing_is_opt_in_and_post_cancellation() {
    let plan = [Stage::Prescale];
    let cancelled = Cell::new(false);
    let cancellation = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut transactions = WorkGuard::new(
        Cancellation::Signal(&cancellation),
        "AutolayoutTransactions",
        MAX_TRANSACTION_WORK,
    )
    .unwrap();
    let mut workspace = TestWorkspace {
        stage_delay: Duration::from_millis(1),
        ..TestWorkspace::default()
    };
    assert_eq!(
        run_stages(&mut workspace, Some(&plan), &mut transactions, None),
        Ok(())
    );

    let mut durations = Vec::new();
    assert_eq!(
        run_stages(
            &mut workspace,
            Some(&plan),
            &mut transactions,
            Some(&mut durations)
        ),
        Ok(())
    );
    assert_eq!(durations.len(), 1);
    assert!(durations[0] > Duration::ZERO);

    workspace.cancel_after = Some(&cancelled);
    let mut cancelled_durations = vec![Duration::ZERO];
    assert!(matches!(
        run_stages(
            &mut workspace,
            Some(&plan),
            &mut transactions,
            Some(&mut cancelled_durations)
        ),
        Err(Failure::Cancelled {
            stage: Stage::Prescale,
            ..
        })
    ));
    assert_eq!(cancelled_durations, [Duration::ZERO]);
}

#[test]
fn extent_uses_width_and_height_and_reports_split_join_retry() {
    let mut workspace = TestWorkspace {
        bounds: Some([
            Point { x: -20.0, y: -5.0 },
            Point {
                x: 29_980.0,
                y: 29_995.0,
            },
        ]),
        used_split_join: true,
        ..TestWorkspace::default()
    };
    let stages = [Stage::NodePlacement, Stage::SwapStuff];
    let mut transactions = WorkGuard::new(
        Cancellation::None,
        "AutolayoutTransactions",
        MAX_TRANSACTION_WORK,
    )
    .unwrap();
    assert_eq!(
        run_stages(&mut workspace, Some(&stages), &mut transactions, None),
        Ok(())
    );
    workspace.events.clear();
    workspace.bounds.as_mut().unwrap()[1].x += 1.0;
    assert_eq!(
        run_stages(&mut workspace, Some(&stages), &mut transactions, None),
        Err(Failure::Dimensions {
            stage: Stage::NodePlacement,
            width: 30_001.0,
            height: 30_000.0,
            retry_split_join: true,
        })
    );
    assert_eq!(
        workspace.events,
        [
            Event::ResetClusters,
            Event::ResetRoutes,
            Event::Run(Stage::NodePlacement)
        ]
    );
}
