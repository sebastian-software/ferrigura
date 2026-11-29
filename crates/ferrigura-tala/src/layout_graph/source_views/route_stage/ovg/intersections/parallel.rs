// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_fastpath.go.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

const PARALLEL_CANDIDATE_THRESHOLD: usize = 20_000;

pub(super) fn worker_count(columns: usize, rows: usize) -> usize {
    if cfg!(target_family = "wasm") || columns * rows < PARALLEL_CANDIDATE_THRESHOLD {
        return 1;
    }
    thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8)
        .min(columns)
}

/// The packed table owns pure predicate results. All work charges and node
/// insertions remain on the caller in the same column-major order.
pub(super) fn evaluate_candidates(
    columns: usize,
    rows: usize,
    workers: usize,
    evaluate: impl Fn(usize, usize) -> (bool, u64) + Sync,
) -> Option<Vec<u64>> {
    let mut results = vec![0; columns * rows];
    let columns_per_worker = columns.div_ceil(workers);
    let aborted = AtomicBool::new(false);
    thread::scope(|scope| {
        for (worker, chunk) in results.chunks_mut(columns_per_worker * rows).enumerate() {
            let evaluate = &evaluate;
            let aborted = &aborted;
            let result = thread::Builder::new().spawn_scoped(scope, move || {
                let evaluated = catch_unwind(AssertUnwindSafe(|| {
                    for (column, output) in chunk.chunks_exact_mut(rows).enumerate() {
                        if aborted.load(Ordering::Acquire) {
                            break;
                        }
                        let column = worker * columns_per_worker + column;
                        for (row, slot) in output.iter_mut().enumerate() {
                            let (add, units) = evaluate(column, row);
                            *slot = units << 1 | u64::from(add);
                        }
                    }
                }));
                if evaluated.is_err() {
                    aborted.store(true, Ordering::Release);
                }
            });
            if result.is_err() {
                aborted.store(true, Ordering::Release);
                break;
            }
        }
    });
    (!aborted.into_inner()).then_some(results)
}
