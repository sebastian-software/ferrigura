// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use crate::limits::{CancelReason, Cancellation, WorkErrorKind};

use super::*;

#[derive(Default)]
struct TestWorkspace<'a> {
    cancel_after: Option<&'a Cell<bool>>,
    failure: Option<&'static str>,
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
        run_stages(&mut workspace, Some(&stages), &mut transactions),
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
fn zero_stages_runs_no_reset_and_default_plan_is_shared() {
    assert!(std::ptr::eq(stage_plan(None), stage_plan(None)));
    let mut workspace = TestWorkspace::default();
    let mut transactions = WorkGuard::new(
        Cancellation::None,
        "AutolayoutTransactions",
        MAX_TRANSACTION_WORK,
    )
    .unwrap();
    assert_eq!(
        run_stages(&mut workspace, Some(&[]), &mut transactions),
        Ok(())
    );
    assert!(workspace.events.is_empty());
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
        run_stages(&mut workspace, Some(&stages), &mut transactions),
        Ok(())
    );
    workspace.events.clear();
    workspace.bounds.as_mut().unwrap()[1].x += 1.0;
    assert_eq!(
        run_stages(&mut workspace, Some(&stages), &mut transactions),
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
