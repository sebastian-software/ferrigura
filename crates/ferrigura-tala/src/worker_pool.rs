// SPDX-License-Identifier: MPL-2.0

//! Bounded persistent worker pool for TALA seed evaluation.
//!
//! Keeps worker threads alive across renders so their `thread_local!` scratch
//! pools (`EDGE_SCRATCH`, `SYMMETRY_SCRATCH`, `DESCENDANT_SCRATCH`, etc.) stay
//! warm without paying OS thread creation and teardown on every diagram.

#[cfg(not(target_family = "wasm"))]
mod imp {
    use std::collections::VecDeque;
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::thread;

    type Job = Box<dyn FnOnce() + Send + 'static>;

    struct Queue {
        jobs: Mutex<VecDeque<Job>>,
        ready: Condvar,
        closed: AtomicBool,
    }

    pub(super) struct WorkerPool {
        queue: Arc<Queue>,
        workers: usize,
        max_queued: usize,
    }

    impl Drop for WorkerPool {
        fn drop(&mut self) {
            self.queue.closed.store(true, Ordering::Release);
            let mut guard = self
                .queue
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.clear();
            self.queue.ready.notify_all();
        }
    }

    impl WorkerPool {
        pub(super) fn with_spawner<F>(desired: usize, max_queued: usize, mut spawn: F) -> Self
        where
            F: FnMut(usize, Box<dyn FnOnce() + Send + 'static>) -> io::Result<()>,
        {
            let queue = Arc::new(Queue {
                jobs: Mutex::new(VecDeque::new()),
                ready: Condvar::new(),
                closed: AtomicBool::new(false),
            });
            let mut workers = 0usize;
            for index in 0..desired {
                let worker_queue = Arc::clone(&queue);
                let runner: Box<dyn FnOnce() + Send + 'static> =
                    Box::new(move || worker_loop(&worker_queue));
                if spawn(index, runner).is_ok() {
                    workers += 1;
                }
            }
            Self {
                queue,
                workers,
                max_queued,
            }
        }

        pub(super) fn try_submit(&self, job: Job) -> Result<(), Job> {
            if self.workers == 0 || self.max_queued == 0 {
                return Err(job);
            }
            let mut guard = self
                .queue
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.len() >= self.max_queued {
                return Err(job);
            }
            guard.push_back(job);
            self.queue.ready.notify_one();
            Ok(())
        }

        #[cfg(test)]
        pub(super) fn queue_len(&self) -> usize {
            self.queue
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len()
        }
    }

    static POOL: OnceLock<WorkerPool> = OnceLock::new();

    fn pool() -> &'static WorkerPool {
        POOL.get_or_init(|| {
            let desired = thread::available_parallelism()
                .map_or(1, std::num::NonZeroUsize::get)
                .min(4)
                .saturating_sub(1)
                .max(1);
            let max_queued = (desired * 8).max(16);
            WorkerPool::with_spawner(desired, max_queued, |index, runner| {
                thread::Builder::new()
                    .name(format!("ferrigura-tala-{index}"))
                    .spawn(runner)
                    .map(|_| ())
            })
        })
    }

    fn worker_loop(queue: &Queue) {
        loop {
            let job = {
                let mut guard = queue
                    .jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while guard.is_empty() && !queue.closed.load(Ordering::Acquire) {
                    guard = queue
                        .ready
                        .wait(guard)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                if guard.is_empty() && queue.closed.load(Ordering::Acquire) {
                    return;
                }
                guard.pop_front()
            };
            if let Some(job) = job {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        }
    }

    /// Enqueues a job on the persistent worker pool if at least one worker started and
    /// the bounded queue has capacity. Returns `false` and drops the job immediately
    /// when no workers are available or the queue is saturated.
    pub(crate) fn try_submit(job: impl FnOnce() + Send + 'static) -> bool {
        pool().try_submit(Box::new(job)).is_ok()
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use imp::try_submit;

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::channel;
    use std::thread;

    use super::imp::WorkerPool;

    #[test]
    fn spawn_failure_rejects_jobs_without_retaining_captured_state() {
        let pool = WorkerPool::with_spawner(3, 16, |_, _| Err(io::Error::other("spawn failed")));
        let sentinel = Arc::new(());
        let captured = Arc::clone(&sentinel);
        let rejected = pool.try_submit(Box::new(move || {
            let _keep = captured;
        }));
        assert!(rejected.is_err());
        drop(rejected);
        assert_eq!(Arc::strong_count(&sentinel), 1);
        assert_eq!(pool.queue_len(), 0);
    }

    #[test]
    fn bounded_queue_rejects_excess_jobs_without_leaking() {
        // Record one "started" worker without running it so queued jobs remain pending.
        let pool = WorkerPool::with_spawner(1, 2, |_, _| Ok(()));
        assert!(pool.try_submit(Box::new(|| {})).is_ok());
        assert!(pool.try_submit(Box::new(|| {})).is_ok());

        let sentinel = Arc::new(());
        let captured = Arc::clone(&sentinel);
        let overflow = pool.try_submit(Box::new(move || {
            let _keep = captured;
        }));
        assert!(overflow.is_err());
        drop(overflow);
        assert_eq!(Arc::strong_count(&sentinel), 1);
        assert_eq!(pool.queue_len(), 2);
    }

    #[test]
    fn partial_spawn_failure_still_executes_submitted_jobs() {
        let attempts = AtomicUsize::new(0);
        let pool = WorkerPool::with_spawner(2, 8, |index, runner| {
            attempts.fetch_add(1, Ordering::Relaxed);
            if index == 0 {
                return Err(io::Error::other("first worker failed"));
            }
            thread::Builder::new()
                .name("ferrigura-tala-test-worker".to_owned())
                .spawn(runner)
                .map(|_| ())
        });
        assert_eq!(attempts.load(Ordering::Relaxed), 2);
        let (tx, rx) = channel();
        assert!(
            pool.try_submit(Box::new(move || {
                let _ = tx.send(42usize);
            }))
            .is_ok()
        );
        assert_eq!(rx.recv().unwrap(), 42);
    }
}
