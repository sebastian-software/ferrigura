// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,flavors_sched,flavors_nosched}.go.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::Duration;

use super::{
    SourceRouteFlavor, SourceRouteFlavorCandidate, SourceRouteFlavorError,
    SourceRouteFlavorResponse,
};
use crate::Error;
use crate::limits::{CancelReason, Cancellation};

use super::super::graph::MAX_ROUTE_SEARCH_FLAVORS;

pub(in super::super) type WorkerResponse<T> =
    Result<SourceRouteFlavorCandidate<T>, SourceRouteFlavorError>;

type WorkerResult<T> = Result<SourceRouteFlavorResponse<T>, SourceRouteFlavor>;

#[derive(Default)]
pub(in super::super) struct WorkerSignals {
    pub(in super::super) caller_cancelled: AtomicBool,
    stopping: AtomicBool,
}

impl WorkerSignals {
    pub(in super::super) fn stopped(&self) -> Option<CancelReason> {
        self.stopping
            .load(Ordering::Acquire)
            .then_some(CancelReason::Cancelled)
    }

    fn cancel(&self) {
        self.stopping.store(true, Ordering::Release);
    }

    fn cancel_from_origin(&self) {
        self.caller_cancelled.store(true, Ordering::Release);
        self.cancel();
    }
}

struct StopWorkers<'a>(&'a WorkerSignals);

impl Drop for StopWorkers<'_> {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

pub(in super::super) fn run_source_route_flavor_workers<P: Send, T: Send>(
    routers: Vec<(SourceRouteFlavor, P)>,
    cancellation: Cancellation<'_>,
    signals: &WorkerSignals,
    worker: impl Fn(P, &WorkerSignals) -> WorkerResponse<T> + Sync,
) -> Result<Vec<SourceRouteFlavorResponse<T>>, SourceRouteFlavorError> {
    check_flavor_count(routers.len())?;
    if cancellation.reason().is_some() {
        signals.cancel_from_origin();
    }
    let capacity = routers.len();
    if capacity <= 1 {
        let mut results = Vec::with_capacity(capacity);
        let cancelled = signals.caller_cancelled.load(Ordering::Acquire);
        for (flavor, router) in routers {
            let result = run_worker(flavor, || worker(router, signals));
            if result.is_err() {
                signals.cancel();
            }
            results.push(result);
        }
        return finish_worker_responses(results, cancellation, cancelled);
    }
    let (send, receive) = sync_channel(capacity);
    thread::scope(|threads| {
        let _stop_on_unwind = StopWorkers(signals);
        let mut iter = routers.into_iter().enumerate();
        let inline_first = if matches!(cancellation, Cancellation::None) {
            iter.next()
        } else {
            None
        };
        for (index, (flavor, router)) in iter {
            let send = send.clone();
            let worker = &worker;
            thread::Builder::new()
                .spawn_scoped(threads, move || {
                    let result = run_worker(flavor, || worker(router, signals));
                    let _ = send.send((index, result));
                })
                .map_err(|_| {
                    SourceRouteFlavorError::Other(Error::InternalInvariant(
                        "starting edge routing flavor workers",
                    ))
                })?;
        }
        if let Some((index, (flavor, router))) = inline_first {
            let result = run_worker(flavor, || worker(router, signals));
            let _ = send.send((index, result));
        }
        drop(send);
        collect_worker_responses(cancellation, receive, capacity, signals)
    })
}

pub(in super::super) fn run_source_route_flavors_inline<P, T>(
    routers: Vec<(SourceRouteFlavor, P)>,
    cancellation: Cancellation<'_>,
    mut worker: impl FnMut(P) -> WorkerResponse<T>,
) -> Result<Vec<SourceRouteFlavorResponse<T>>, SourceRouteFlavorError> {
    check_flavor_count(routers.len())?;
    let completed: Vec<_> = routers
        .into_iter()
        .map(|(flavor, router)| run_worker(flavor, || worker(router)))
        .collect();
    finish_worker_responses(completed, cancellation, false)
}

fn check_flavor_count(count: usize) -> Result<(), SourceRouteFlavorError> {
    if count as u64 > MAX_ROUTE_SEARCH_FLAVORS {
        return Err(SourceRouteFlavorError::SearchLimit);
    }
    Ok(())
}

fn run_worker<T>(
    flavor: SourceRouteFlavor,
    worker: impl FnOnce() -> WorkerResponse<T>,
) -> WorkerResult<T> {
    match catch_unwind(AssertUnwindSafe(worker)) {
        Ok(result) => Ok(SourceRouteFlavorResponse { flavor, result }),
        Err(_) => Err(flavor),
    }
}

fn collect_worker_responses<T>(
    cancellation: Cancellation<'_>,
    receive: Receiver<(usize, WorkerResult<T>)>,
    capacity: usize,
    signals: &WorkerSignals,
) -> Result<Vec<SourceRouteFlavorResponse<T>>, SourceRouteFlavorError> {
    let mut results = Vec::with_capacity(capacity);
    let mut cancelled = signals.caller_cancelled.load(Ordering::Acquire);
    loop {
        let (index, result) = if cancelled || matches!(cancellation, Cancellation::None) {
            let Ok(result) = receive.recv() else { break };
            result
        } else {
            // Only the originating thread can call a borrowed cancellation callback.
            // A waiting caller continues signalling its scoped workers even when no
            // worker has completed yet.
            if cancellation.reason().is_some() {
                cancelled = true;
                signals.cancel_from_origin();
                continue;
            }
            match receive.recv_timeout(Duration::from_millis(1)) {
                Ok(result) => result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };
        if result.is_err() {
            signals.cancel();
        }
        results.push((index, result));
    }
    results.sort_unstable_by_key(|(index, _)| *index);
    finish_worker_responses(
        results.into_iter().map(|(_, result)| result),
        cancellation,
        cancelled,
    )
}

fn finish_worker_responses<T>(
    ordered: impl IntoIterator<Item = WorkerResult<T>>,
    cancellation: Cancellation<'_>,
    cancelled: bool,
) -> Result<Vec<SourceRouteFlavorResponse<T>>, SourceRouteFlavorError> {
    let responses = ordered
        .into_iter()
        .map(|result| result.map_err(SourceRouteFlavorError::WorkerPanic))
        .collect::<Result<Vec<_>, _>>()?;
    if cancelled || cancellation.reason().is_some() {
        return Err(SourceRouteFlavorError::Other(Error::Cancelled));
    }
    Ok(responses)
}

#[cfg(test)]
mod tests;
