// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_fanout.go.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::Duration;

use crate::limits::{CancelReason, WorkErrorKind, scoring::EDGE_LENGTH_CHUNK_NODES as CHUNK_NODES};

use super::{
    Cancellation, NodeTerms, ScoringPoll, WorkError, symmetry_workspace, worker_invariant_failure,
};

enum ChunkResult {
    Scored(Result<[f64; CHUNK_NODES], WorkError>),
    Panicked,
}

struct Batch<'a> {
    terms: &'a NodeTerms<'a>,
    results: Vec<OnceLock<ChunkResult>>,
    next: AtomicUsize,
}

impl NodeTerms<'_> {
    pub(super) fn sum_shared(
        &self,
        helpers: usize,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        let batch = Batch {
            terms: self,
            results: (0..self.nodes.len().div_ceil(CHUNK_NODES))
                .map(|_| OnceLock::new())
                .collect(),
            // Each scoped helper starts with one chunk, then joins the
            // caller in claiming the remaining chunks.
            next: AtomicUsize::new(1 + helpers),
        };
        // Callers can borrow a non-Sync callback. Helpers only read the
        // mirrored cancellation reason while the origin evaluates or waits.
        let signal = OnceLock::new();
        let refresh = || {
            signal.get().copied().or_else(|| {
                cancellation.reason().inspect(|reason| {
                    let _ = signal.set(*reason);
                })
            })
        };
        thread::scope(|scope| {
            let (send, receive) = sync_channel(helpers);
            let signal = &signal;
            let batch = &batch;
            let signalled = matches!(cancellation, Cancellation::Signal(_));
            for first in 1..=helpers {
                let send = send.clone();
                scope.spawn(move || {
                    let read = || signal.get().copied();
                    let cancellation = if signalled {
                        Cancellation::Signal(&read)
                    } else {
                        Cancellation::None
                    };
                    batch.work([first], cancellation);
                    let _ = send.send(());
                });
            }
            drop(send);
            let caller_cancellation = if signalled {
                Cancellation::Signal(&refresh)
            } else {
                Cancellation::None
            };
            batch.work([0], caller_cancellation);
            if signalled {
                wait_with_signal(&receive, &refresh);
            }
        });
        let total = batch.total()?;
        if let Some(reason) = signal.get().copied() {
            return Err(WorkError {
                location: "EdgeLength",
                kind: WorkErrorKind::Cancelled(reason),
            });
        }
        Ok(total)
    }
}

fn wait_with_signal(receive: &Receiver<()>, refresh: &impl Fn() -> Option<CancelReason>) {
    loop {
        match receive.recv_timeout(Duration::from_millis(1)) {
            Ok(()) => (),
            Err(RecvTimeoutError::Timeout) => {
                refresh();
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

impl Batch<'_> {
    fn work(&self, initial: impl IntoIterator<Item = usize>, cancellation: Cancellation<'_>) {
        let poll = ScoringPoll::deferred(cancellation);
        let mut symmetry = symmetry_workspace(cancellation);
        let dynamic = std::iter::from_fn(|| {
            let index = self.next.fetch_add(1, Ordering::Relaxed);
            (index < self.results.len()).then_some(index)
        });
        for index in initial.into_iter().chain(dynamic) {
            let start = index * CHUNK_NODES;
            let end = (start + CHUNK_NODES).min(self.terms.nodes.len());
            let chunk = catch_unwind(AssertUnwindSafe(|| {
                let mut scores = [0.0; CHUNK_NODES];
                for (score, &node) in scores.iter_mut().zip(&self.terms.nodes[start..end]) {
                    *score = self.terms.term(node, cancellation, &poll, &mut symmetry)?;
                }
                Ok(scores)
            }));
            let initialized = self.results[index].set(match chunk {
                Ok(scores) => ChunkResult::Scored(scores),
                Err(_) => ChunkResult::Panicked,
            });
            if initialized.is_err() {
                worker_invariant_failure();
            }
        }
    }

    fn total(self) -> Result<f64, WorkError> {
        if self
            .results
            .iter()
            .any(|chunk| matches!(chunk.get(), Some(ChunkResult::Panicked)))
        {
            worker_invariant_failure();
        }
        let mut total = 0.0;
        for (index, chunk) in self.results.into_iter().enumerate() {
            let Some(ChunkResult::Scored(scores)) = chunk.into_inner() else {
                worker_invariant_failure();
            };
            let remaining = self.terms.nodes.len() - index * CHUNK_NODES;
            for value in scores?.into_iter().take(remaining) {
                total += value;
            }
        }
        Ok(total)
    }
}
