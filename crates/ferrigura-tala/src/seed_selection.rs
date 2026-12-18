// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{layout,result,seeds_sched,seeds_nosched}.go.

use std::fmt;
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{
    AtomicBool, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release,
};
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::sync_channel;
use std::thread;
#[cfg(not(target_family = "wasm"))]
use std::time::Duration;

use serde_json::Value;

#[cfg(any(test, feature = "oracle-probes"))]
use crate::Error;
pub use crate::quality::LayoutScore;

pub mod completed;
pub mod refinement;

const DEFAULT_SEEDS: [i64; 3] = [1, 2, 3];
const MAX_SEEDS: usize = 16;
const MAX_SEED_ENTRIES: usize = MAX_SEEDS * 4;
const DEFAULT_MAX_CONCURRENCY: usize = 4;

/// Seeds to evaluate and maximum number of simultaneous attempts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Absent seeds use the package defaults. An explicit empty list is invalid.
    pub seeds: Option<Vec<i64>>,
    /// Zero uses the package default.
    pub max_concurrency: i32,
}

/// Returns an independent copy of the package defaults.
pub fn default_options() -> Options {
    Options {
        seeds: Some(DEFAULT_SEEDS.to_vec()),
        max_concurrency: i32::try_from(default_concurrency()).unwrap_or(1),
    }
}

fn default_concurrency() -> usize {
    thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .min(DEFAULT_MAX_CONCURRENCY)
}

pub(crate) struct LayoutRun<'a> {
    pub plan: SeedPlan,
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl LayoutRun<'static> {
    pub(crate) fn with_defaults() -> Self {
        Self {
            plan: SeedPlan {
                seeds: DEFAULT_SEEDS.to_vec(),
                concurrency: default_concurrency().min(DEFAULT_SEEDS.len()),
            },
            cancelled: &|| false,
        }
    }
}

impl LayoutRun<'_> {
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn coordinate<T: Send>(
        &self,
        run: impl Fn(i64) -> Result<Scored<T>, Error> + Sync,
    ) -> Result<T, Error> {
        let selected = self
            .plan
            .coordinate(self.cancelled, |_, seed| run(seed))
            .map_err(|error| match error {
                SelectionError::Cancelled => Error::Cancelled,
                SelectionError::AllFailed(failures) => failures
                    .into_iter()
                    .find_map(|failure| match failure.error {
                        AttemptError::Failed(error) => Some(error),
                        AttemptError::Panicked => None,
                    })
                    .unwrap_or(Error::InvalidGraph),
            })?;
        Ok(selected.result.candidate)
    }
}

/// Callback invoked by `SeedPlan::coordinate_pooled` for each seed attempt.
pub(crate) type PooledSeedRunner<T, E> =
    Arc<dyn Fn(usize, i64, &(dyn Fn() -> bool + Sync)) -> Result<Scored<T>, E> + Send + Sync>;

/// Resolved seed order and upper bound for simultaneous complete attempts.
#[derive(Debug, PartialEq, Eq)]
pub struct SeedPlan {
    seeds: Vec<i64>,
    concurrency: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    EmptySeeds,
    TooManyEntries,
    TooManySeeds,
    InvalidGraphSeeds,
    InvalidSeed { index: usize },
    InvalidConcurrency,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySeeds => f.write_str("tala requires at least one seed"),
            Self::TooManyEntries => {
                write!(f, "tala accepts at most {MAX_SEED_ENTRIES} seed entries")
            }
            Self::TooManySeeds => write!(f, "tala supports at most {MAX_SEEDS} unique seeds"),
            Self::InvalidGraphSeeds => {
                f.write_str("tala-seeds must be a list of signed 64-bit integers")
            }
            Self::InvalidSeed { index } => write!(
                f,
                "invalid tala seed at index {index}: must be a signed 64-bit integer"
            ),
            Self::InvalidConcurrency => write!(
                f,
                "tala MaxConcurrency must be between 1 and {MAX_SEEDS}, or zero for the default"
            ),
        }
    }
}

impl std::error::Error for PlanError {}

impl SeedPlan {
    /// Preconfigured graph data takes precedence over caller options if present.
    ///
    /// # Errors
    /// Rejects an empty seed list, excessive entries or distinct seeds, and
    /// concurrency outside the allowed range.
    pub fn new(
        graph_seeds: Option<&[i64]>,
        seeds: Option<&[i64]>,
        concurrency: i32,
    ) -> Result<Self, PlanError> {
        let seeds = normalize_seeds(graph_seeds.or(seeds).unwrap_or(&DEFAULT_SEEDS))?;
        let concurrency =
            usize::try_from(concurrency).map_err(|_| PlanError::InvalidConcurrency)?;
        let concurrency = match concurrency {
            0 => default_concurrency(),
            1..=MAX_SEEDS => concurrency,
            _ => return Err(PlanError::InvalidConcurrency),
        };
        Ok(Self {
            concurrency: concurrency.min(seeds.len()),
            seeds,
        })
    }

    pub(crate) fn from_options(
        graph_seeds: Option<&Value>,
        options: &Options,
    ) -> Result<Self, PlanError> {
        let graph_seeds = graph_seeds.map(parse_graph_seeds).transpose()?;
        Self::new(
            graph_seeds.as_deref(),
            options.seeds.as_deref(),
            options.max_concurrency,
        )
    }

    pub fn seeds(&self) -> &[i64] {
        &self.seeds
    }

    pub fn concurrency(&self) -> usize {
        self.concurrency
    }

    /// Runs all indexed seed attempts before selecting or rejecting a result.
    ///
    /// Lower scores win. On an exact score tie the later configured seed wins,
    /// independently of worker completion order. The selected payload is
    /// transferred unchanged.
    ///
    /// # Errors
    /// Returns cancellation after all workers finish or the failures from every
    /// attempted seed in configured order when none produced a result.
    pub fn coordinate<T: Send, E: Send>(
        &self,
        cancelled: impl Fn() -> bool + Sync,
        run: impl Fn(usize, i64) -> Result<Scored<T>, E> + Sync,
    ) -> Result<Selected<T>, SelectionError<E>> {
        let mut selection = Selection::new(self.seeds.len());
        let attempt = |index: usize| {
            let seed = self.seeds[index];
            let result = match catch_unwind(AssertUnwindSafe(|| run(index, seed))) {
                Ok(result) => result.map_err(AttemptError::Failed),
                Err(_) => Err(AttemptError::Panicked),
            };
            (index, seed, result)
        };
        if self.concurrency == 1 || cfg!(target_family = "wasm") {
            for index in 0..self.seeds.len() {
                let (index, seed, result) = attempt(index);
                selection.consider(index, seed, result);
            }
        } else {
            let next = AtomicUsize::new(0);
            let (send, receive) = sync_channel(self.seeds.len());
            thread::scope(|workers| {
                for _ in 1..self.concurrency {
                    let send = send.clone();
                    let next = &next;
                    let attempt = &attempt;
                    workers.spawn(move || {
                        loop {
                            let index = next.fetch_add(1, Relaxed);
                            if index >= self.seeds.len() {
                                break;
                            }
                            if send.send(attempt(index)).is_err() {
                                break;
                            }
                        }
                    });
                }
                // Run one worker on the calling thread to reuse its thread-local scratch pools
                // and spawn one fewer OS thread per layout.
                loop {
                    let index = next.fetch_add(1, Relaxed);
                    if index >= self.seeds.len() {
                        break;
                    }
                    let (idx, seed, result) = attempt(index);
                    selection.consider(idx, seed, result);
                }
                drop(send);
                for (index, seed, result) in receive {
                    selection.consider(index, seed, result);
                }
            });
        }
        selection.finish(cancelled())
    }

    /// Runs indexed seed attempts using the crate's persistent worker pool so
    /// worker thread-local scratch buffers stay warm across layouts.
    pub(crate) fn coordinate_pooled<T: Send + 'static, E: Send + 'static>(
        &self,
        cancelled: impl Fn() -> bool + Sync,
        run: PooledSeedRunner<T, E>,
    ) -> Result<Selected<T>, SelectionError<E>> {
        #[cfg(not(target_family = "wasm"))]
        {
            self.coordinate_pooled_with(cancelled, run, crate::worker_pool::try_submit)
        }
        #[cfg(target_family = "wasm")]
        {
            self.coordinate_pooled_inline(cancelled, run)
        }
    }

    #[cfg(target_family = "wasm")]
    fn coordinate_pooled_inline<T: Send + 'static, E: Send + 'static>(
        &self,
        cancelled: impl Fn() -> bool + Sync,
        run: PooledSeedRunner<T, E>,
    ) -> Result<Selected<T>, SelectionError<E>> {
        let mut selection = Selection::new(self.seeds.len());
        let stop = Arc::new(AtomicBool::new(cancelled()));
        let caller_poll = || {
            if stop.load(Acquire) {
                return true;
            }
            if cancelled() {
                stop.store(true, Release);
                return true;
            }
            false
        };
        for (index, &seed) in self.seeds.iter().enumerate() {
            if caller_poll() {
                break;
            }
            let result = match catch_unwind(AssertUnwindSafe(|| run(index, seed, &caller_poll))) {
                Ok(result) => result.map_err(AttemptError::Failed),
                Err(_) => Err(AttemptError::Panicked),
            };
            selection.consider(index, seed, result);
        }
        selection.finish(stop.load(Acquire) || cancelled())
    }

    #[cfg(not(target_family = "wasm"))]
    fn coordinate_pooled_with<T: Send + 'static, E: Send + 'static>(
        &self,
        cancelled: impl Fn() -> bool + Sync,
        run: PooledSeedRunner<T, E>,
        submit: impl Fn(Box<dyn FnOnce() + Send + 'static>) -> bool,
    ) -> Result<Selected<T>, SelectionError<E>> {
        let mut selection = Selection::new(self.seeds.len());
        let stop = Arc::new(AtomicBool::new(cancelled()));
        let caller_poll = || {
            if stop.load(Acquire) {
                return true;
            }
            if cancelled() {
                stop.store(true, Release);
                return true;
            }
            false
        };
        if self.concurrency == 1 {
            for (index, &seed) in self.seeds.iter().enumerate() {
                if caller_poll() {
                    break;
                }
                let result = match catch_unwind(AssertUnwindSafe(|| run(index, seed, &caller_poll)))
                {
                    Ok(result) => result.map_err(AttemptError::Failed),
                    Err(_) => Err(AttemptError::Panicked),
                };
                selection.consider(index, seed, result);
            }
            return selection.finish(stop.load(Acquire) || cancelled());
        }

        struct CancelOnDrop(Arc<AtomicBool>);
        impl Drop for CancelOnDrop {
            fn drop(&mut self) {
                self.0.store(true, Release);
            }
        }

        let _cancel_guard = CancelOnDrop(Arc::clone(&stop));
        let seeds: Arc<[i64]> = Arc::from(self.seeds.as_slice());
        let total = seeds.len();
        let next = Arc::new(AtomicUsize::new(0));
        let (send, receive) = sync_channel(total);

        let mut dispatched = 0usize;
        for _ in 1..self.concurrency {
            let send = send.clone();
            let next = Arc::clone(&next);
            let seeds = Arc::clone(&seeds);
            let run = Arc::clone(&run);
            let stop = Arc::clone(&stop);
            if submit(Box::new(move || {
                let worker_poll = || stop.load(Acquire);
                loop {
                    let index = next.fetch_add(1, Relaxed);
                    if index >= seeds.len() {
                        break;
                    }
                    let seed = seeds[index];
                    let result =
                        match catch_unwind(AssertUnwindSafe(|| run(index, seed, &worker_poll))) {
                            Ok(result) => result.map_err(AttemptError::Failed),
                            Err(_) => Err(AttemptError::Panicked),
                        };
                    if send.send((index, seed, result)).is_err() {
                        break;
                    }
                }
            })) {
                dispatched += 1;
            }
        }
        drop(send);

        let mut completed = 0usize;
        {
            let _parallel_seed = (dispatched > 0).then(crate::worker_pool::enter_parallel_seed);
            loop {
                let index = next.fetch_add(1, Relaxed);
                if index >= total {
                    break;
                }
                let _ = caller_poll();
                let seed = seeds[index];
                let result = match catch_unwind(AssertUnwindSafe(|| run(index, seed, &caller_poll)))
                {
                    Ok(result) => result.map_err(AttemptError::Failed),
                    Err(_) => Err(AttemptError::Panicked),
                };
                selection.consider(index, seed, result);
                completed += 1;
            }
        }

        while completed < total {
            if stop.load(Acquire) {
                match receive.recv() {
                    Ok((index, seed, result)) => {
                        selection.consider(index, seed, result);
                        completed += 1;
                    }
                    Err(_) => break,
                }
            } else {
                if cancelled() {
                    stop.store(true, Release);
                    continue;
                }
                match receive.recv_timeout(Duration::from_millis(5)) {
                    Ok((index, seed, result)) => {
                        selection.consider(index, seed, result);
                        completed += 1;
                    }
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        }
        selection.finish(stop.load(Acquire) || cancelled())
    }
}

fn parse_graph_seeds(raw: &Value) -> Result<Vec<i64>, PlanError> {
    let entries = raw.as_array().ok_or(PlanError::InvalidGraphSeeds)?;
    if entries.len() > MAX_SEED_ENTRIES {
        return Err(PlanError::TooManyEntries);
    }
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let seed = match entry {
                Value::String(text) => text.parse().ok(),
                Value::Number(number) => number.as_i64().or_else(|| {
                    // Go prints an integral float as decimal only below 1e6.
                    // Its scientific notation cannot be parsed as a base-10 seed.
                    number
                        .as_f64()
                        .filter(|value| value.fract() == 0.0 && value.abs() < 1e6)
                        .and_then(|value| format!("{value:.0}").parse().ok())
                }),
                _ => None,
            };
            seed.ok_or(PlanError::InvalidSeed { index })
        })
        .collect()
}

fn normalize_seeds(seeds: &[i64]) -> Result<Vec<i64>, PlanError> {
    if seeds.is_empty() {
        return Err(PlanError::EmptySeeds);
    }
    if seeds.len() > MAX_SEED_ENTRIES {
        return Err(PlanError::TooManyEntries);
    }
    let mut unique = Vec::with_capacity(seeds.len().min(MAX_SEEDS));
    for &seed in seeds {
        if !unique.contains(&seed) {
            unique.push(seed);
            if unique.len() > MAX_SEEDS {
                return Err(PlanError::TooManySeeds);
            }
        }
    }
    Ok(unique)
}

#[derive(Debug, PartialEq)]
pub struct Scored<T> {
    pub score: LayoutScore,
    pub candidate: T,
}

#[derive(Debug, PartialEq)]
pub struct Selected<T> {
    pub index: usize,
    pub seed: i64,
    pub result: Scored<T>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AttemptError<E> {
    Failed(E),
    Panicked,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SeedFailure<E> {
    pub seed: i64,
    pub error: AttemptError<E>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SelectionError<E> {
    Cancelled,
    AllFailed(Vec<SeedFailure<E>>),
}

impl<E: fmt::Display> fmt::Display for SelectionError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("tala layout stopped before all seeds completed"),
            Self::AllFailed(failures) => {
                f.write_str("all TALA seed attempts failed")?;
                for failure in failures {
                    write!(f, "\nseed {}: ", failure.seed)?;
                    match &failure.error {
                        AttemptError::Failed(error) => write!(f, "{error}")?,
                        AttemptError::Panicked => {
                            f.write_str("TALA seed layout failed due to an internal invariant")?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for SelectionError<E> {}

struct Selection<T, E> {
    best: Option<Selected<T>>,
    errors: Vec<Option<SeedFailure<E>>>,
}

impl<T, E> Selection<T, E> {
    fn new(attempts: usize) -> Self {
        Self {
            best: None,
            errors: (0..attempts).map(|_| None).collect(),
        }
    }

    fn consider(&mut self, index: usize, seed: i64, attempt: Result<Scored<T>, AttemptError<E>>) {
        match attempt {
            Err(error) => self.errors[index] = Some(SeedFailure { seed, error }),
            Ok(result)
                if self.best.as_ref().is_none_or(|best| {
                    let order = result.score.compare(best.result.score);
                    order.is_lt() || order.is_eq() && index > best.index
                }) =>
            {
                self.best = Some(Selected {
                    index,
                    seed,
                    result,
                });
            }
            Ok(_) => {}
        }
    }

    fn finish(self, cancelled: bool) -> Result<Selected<T>, SelectionError<E>> {
        if cancelled {
            return Err(SelectionError::Cancelled);
        }
        self.best
            .ok_or_else(|| SelectionError::AllFailed(self.errors.into_iter().flatten().collect()))
    }
}

#[cfg(test)]
mod tests;
