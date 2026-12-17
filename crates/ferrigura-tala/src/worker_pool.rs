// SPDX-License-Identifier: MPL-2.0

//! Bounded persistent worker pool for TALA seed evaluation.
//!
//! Keeps worker threads alive across renders so their `thread_local!` scratch
//! pools (`EDGE_SCRATCH`, `SYMMETRY_SCRATCH`, `DESCENDANT_SCRATCH`, etc.) stay
//! warm without paying OS thread creation and teardown on every diagram.

#[cfg(not(target_family = "wasm"))]
mod imp {
    use std::collections::VecDeque;
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::thread;

    type Job = Box<dyn FnOnce() + Send + 'static>;

    struct Queue {
        jobs: Mutex<VecDeque<Job>>,
        ready: Condvar,
    }

    struct WorkerPool {
        queue: Arc<Queue>,
    }

    static POOL: OnceLock<WorkerPool> = OnceLock::new();

    fn pool() -> &'static WorkerPool {
        POOL.get_or_init(|| {
            let workers = thread::available_parallelism()
                .map_or(1, std::num::NonZeroUsize::get)
                .min(4)
                .saturating_sub(1)
                .max(1);
            let queue = Arc::new(Queue {
                jobs: Mutex::new(VecDeque::new()),
                ready: Condvar::new(),
            });
            for index in 0..workers {
                let queue = Arc::clone(&queue);
                let _ = thread::Builder::new()
                    .name(format!("ferrigura-tala-{index}"))
                    .spawn(move || worker_loop(&queue));
            }
            WorkerPool { queue }
        })
    }

    fn worker_loop(queue: &Queue) {
        loop {
            let job = {
                let mut guard = queue
                    .jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while guard.is_empty() {
                    guard = queue
                        .ready
                        .wait(guard)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                guard.pop_front()
            };
            if let Some(job) = job {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        }
    }

    pub(crate) fn submit(job: impl FnOnce() + Send + 'static) {
        let pool = pool();
        let mut guard = pool
            .queue
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.push_back(Box::new(job));
        pool.queue.ready.notify_one();
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use imp::submit;
