// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{route_flavor_worker,cancellation,edge_routing_stage_resource}_test.go.

use std::fmt;
use std::panic::panic_any;
use std::sync::Barrier;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use super::super::super::SourceRouteGuard;
use super::super::super::graph::MAX_EDGE_ROUTING_WORK;
use super::super::super::route_search_work::{
    MAX_ROUTE_SEARCH_WORK, RouteLimit, SourceRouteSearchBudget, SourceRouteSearchWork,
};
use super::*;
use crate::ovg_seed::RouteScan;

const FLAVORS: [SourceRouteFlavor; 3] = [
    SourceRouteFlavor::ShortestToLongest,
    SourceRouteFlavor::LongestToShortest,
    SourceRouteFlavor::Default,
];

fn routers() -> Vec<(SourceRouteFlavor, SourceRouteFlavor)> {
    FLAVORS.into_iter().zip(FLAVORS).collect()
}

fn success<T>(distance: f64, value: T) -> WorkerResponse<T> {
    Ok(SourceRouteFlavorCandidate { distance, value })
}

fn worker_failure<T>(
    result: Result<Vec<SourceRouteFlavorResponse<T>>, SourceRouteFlavorError>,
) -> SourceRouteFlavorError {
    match result {
        Ok(_) => panic!("expected failure without flavor responses"),
        Err(error) => error,
    }
}

struct SensitivePanic(std::sync::Arc<AtomicBool>);

impl fmt::Display for SensitivePanic {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.store(true, Ordering::Relaxed);
        out.write_str("sensitive payload\ngoroutine 1 [running]:")
    }
}

#[test]
fn source_route_flavor_panic_is_fatal_despite_success() {
    let completed = AtomicUsize::default();
    let formatted = std::sync::Arc::new(AtomicBool::default());
    let error = worker_failure(run_source_route_flavor_workers(
        routers(),
        Cancellation::None,
        &WorkerSignals::default(),
        |flavor, _| {
            if flavor == FLAVORS[0] {
                panic_any(SensitivePanic(formatted.clone()));
            }
            let distance = completed.fetch_add(1, Ordering::Relaxed) + 1;
            success(distance as f64, ())
        },
    ));
    assert_eq!(error, SourceRouteFlavorError::WorkerPanic(FLAVORS[0]));
    let message = error.into_layout_error().to_string();
    assert!(message.contains("ShortestToLongest"));
    assert!(!message.contains("sensitive payload") && !message.contains("goroutine "));
    assert!(!formatted.load(Ordering::Relaxed));
    assert_eq!(completed.load(Ordering::Relaxed), 2);
}

#[test]
fn source_all_route_flavor_panics_use_first_declared_flavor() {
    for _ in 0..25 {
        let error = worker_failure(run_source_route_flavor_workers(
            routers(),
            Cancellation::None,
            &WorkerSignals::default(),
            |flavor, _| -> WorkerResponse<()> { panic!("panic from {flavor:?}") },
        ));
        assert_eq!(error, SourceRouteFlavorError::WorkerPanic(FLAVORS[0]));
        assert_eq!(
            error.into_layout_error(),
            Error::InternalInvariant("edge routing flavor ShortestToLongest")
        );
        assert!(!error.into_layout_error().to_string().contains("panic from"));
    }
}

struct Active<'a>(&'a AtomicUsize);
impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[test]
fn source_route_flavor_panic_cancels_and_drains_workers() {
    let ready = Barrier::new(FLAVORS.len());
    let active = AtomicUsize::default();
    let cancelled = AtomicUsize::default();
    let cancellation = SourceRouteFlavorError::Other(Error::Cancelled);
    let error = worker_failure(run_source_route_flavor_workers(
        routers(),
        Cancellation::None,
        &WorkerSignals::default(),
        |flavor, signals| -> WorkerResponse<()> {
            active.fetch_add(1, Ordering::Relaxed);
            let _active = Active(&active);
            ready.wait();
            assert!(flavor != FLAVORS[0], "stop siblings");
            let deadline = Instant::now() + Duration::from_secs(5);
            while signals.stopped().is_none() && Instant::now() < deadline {
                thread::yield_now();
            }
            assert_eq!(signals.stopped(), Some(CancelReason::Cancelled));
            cancelled.fetch_add(1, Ordering::Relaxed);
            Err(cancellation)
        },
    ));
    assert_eq!(error, SourceRouteFlavorError::WorkerPanic(FLAVORS[0]));
    assert_eq!(cancelled.load(Ordering::Relaxed), 2);
    assert_eq!(active.load(Ordering::Relaxed), 0);
}

#[test]
fn source_collect_route_flavor_responses_preserves_cancellation() {
    let (send, receive) = sync_channel::<(usize, WorkerResult<()>)>(0);
    drop(send);
    let error = worker_failure(collect_worker_responses(
        Cancellation::Signal(&|| Some(CancelReason::Cancelled)),
        receive,
        0,
        &WorkerSignals::default(),
    ));
    assert_eq!(error.into_layout_error(), Error::Cancelled);
}

#[test]
fn source_route_flavor_origin_cancellation_drains_live_workers() {
    let started = AtomicUsize::default();
    let done = AtomicUsize::default();
    let caller = || {
        (started.load(Ordering::Acquire) == FLAVORS.len()).then_some(CancelReason::DeadlineExceeded)
    };
    let error = worker_failure(run_source_route_flavor_workers(
        routers(),
        Cancellation::Signal(&caller),
        &WorkerSignals::default(),
        |_, signals| -> WorkerResponse<()> {
            started.fetch_add(1, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(5);
            while signals.stopped().is_none() && Instant::now() < deadline {
                thread::yield_now();
            }
            assert!(signals.stopped().is_some());
            assert!(signals.caller_cancelled.load(Ordering::Acquire));
            done.fetch_add(1, Ordering::Relaxed);
            Err(SourceRouteFlavorError::Other(Error::Cancelled))
        },
    ));
    assert_eq!(error.into_layout_error(), Error::Cancelled);
    assert_eq!(done.load(Ordering::Relaxed), FLAVORS.len());
}

#[test]
fn source_concurrent_route_flavors_share_exact_aggregate_budget() {
    const STEPS: usize = 1_000;
    const STAGE_LIMIT: u64 = 2 * STEPS as u64;
    let mut stage = SourceRouteGuard::new(Cancellation::None, STAGE_LIMIT).unwrap();
    let origin = SourceRouteSearchBudget::new(&mut stage);
    let signals = WorkerSignals::default();
    let parallel = origin.worker_budget(&signals.caller_cancelled);
    let routers = [FLAVORS[2], FLAVORS[0]].map(|flavor| {
        let work =
            SourceRouteSearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, Some(&origin))
                .unwrap();
        (flavor, work.progress())
    });
    let ready = Barrier::new(routers.len());
    let result = run_source_route_flavor_workers(
        routers.into(),
        Cancellation::None,
        &signals,
        |progress, signals| {
            let stop = || signals.stopped();
            let mut work = SourceRouteSearchWork::resume_in_worker(
                progress,
                Cancellation::Signal(&stop),
                Some(&parallel),
            );
            ready.wait();
            for _ in 0..STEPS {
                RouteScan::step(&mut work).map_err(SourceRouteFlavorError::Other)?;
            }
            success(0.0, (work.used(), work.progress()))
        },
    )
    .unwrap();
    origin.collect_worker_budget(parallel);
    assert_eq!(
        result
            .iter()
            .map(|response| response.flavor)
            .collect::<Vec<_>>(),
        [FLAVORS[2], FLAVORS[0]]
    );
    let [first, second] = result.try_into().ok().unwrap();
    let (first_used, first) = first.result.unwrap().value;
    let (second_used, _) = second.result.unwrap().value;
    assert_eq!([first_used, second_used], [STEPS as u64; 2]);
    let mut first =
        SourceRouteSearchWork::resume_at_origin(first, Cancellation::None, Some(&origin));
    assert_eq!(RouteScan::step(&mut first), Err(Error::WorkLimit));
    assert_eq!(first.limit_refused(), Some(RouteLimit::Aggregate));
    drop(origin);
    assert_eq!(stage.used(), STAGE_LIMIT);
}

#[test]
fn source_route_flavor_panic_finishes_deferred_work_before_collection() {
    let mut stage = SourceRouteGuard::new(Cancellation::None, MAX_EDGE_ROUTING_WORK).unwrap();
    let origin = SourceRouteSearchBudget::new(&mut stage);
    let signals = WorkerSignals::default();
    let parallel = origin.worker_budget(&signals.caller_cancelled);
    let work = SourceRouteSearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, Some(&origin))
        .unwrap();
    let workers = vec![(FLAVORS[0], work.progress())];
    let failure = worker_failure(run_source_route_flavor_workers(
        workers,
        Cancellation::None,
        &signals,
        |progress, signals| -> WorkerResponse<()> {
            let stop = || signals.stopped();
            let mut work = SourceRouteSearchWork::resume_in_worker(
                progress,
                Cancellation::Signal(&stop),
                Some(&parallel),
            );
            let result: Result<(), Error> = work.run_bound(|work| {
                RouteScan::add(work, 13)?;
                panic!("after charging work");
            });
            result.map_err(SourceRouteFlavorError::Other)?;
            success(0.0, ())
        },
    ));
    assert_eq!(failure, SourceRouteFlavorError::WorkerPanic(FLAVORS[0]));
    origin.collect_worker_budget(parallel);
    drop(origin);
    assert_eq!(stage.used(), 13);
}

#[test]
fn source_inline_route_flavors_complete_all_workers_before_reporting_panic() {
    let mut complete = Vec::new();
    let error = worker_failure(run_source_route_flavors_inline(
        routers(),
        Cancellation::None,
        |flavor| {
            complete.push(flavor);
            assert!(flavor != FLAVORS[0], "earliest worker panic");
            success(0.0, ())
        },
    ));
    assert_eq!(complete, FLAVORS);
    assert_eq!(error, SourceRouteFlavorError::WorkerPanic(FLAVORS[0]));
}
