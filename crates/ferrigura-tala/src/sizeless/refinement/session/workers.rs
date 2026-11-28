// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length_fanout,graph}.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use super::super::Work;
use crate::Error;

const MIN_PARALLEL_WORK: usize = 128;
const WORK_PER_HELPER: usize = 96;
const NODES_PER_CHUNK: usize = 8;
pub(super) const WORKER_INVARIANT_FAILURE: &str = "TALA EdgeLength worker invariant failure";

pub(in crate::sizeless::refinement) fn available_workers(nodes: usize) -> usize {
    if nodes > 10 {
        thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    } else {
        1
    }
}

fn worker_count(nodes: usize, processors: usize) -> usize {
    match nodes {
        0 => 0,
        1..=10 => 1,
        _ => nodes.min(processors.max(1)),
    }
}

pub(in crate::sizeless::refinement) fn helper_count(
    nodes: usize,
    edges: usize,
    workers: usize,
) -> usize {
    let work = nodes.saturating_add(edges);
    if worker_count(nodes, workers) <= 1 || work < MIN_PARALLEL_WORK {
        return 0;
    }
    (work / WORK_PER_HELPER)
        .min(workers - 1)
        .min(nodes.div_ceil(NODES_PER_CHUNK) - 1)
}

pub(in crate::sizeless::refinement) fn sum_node_terms<S>(
    order: &[usize],
    edges: usize,
    workers: usize,
    work: &mut Work,
    initialize: impl Fn() -> S + Sync,
    score: impl Fn(&S, usize, &mut Work) -> Result<f64, Error> + Sync,
) -> Result<f64, Error> {
    let helpers = helper_count(order.len(), edges, workers);
    if helpers == 0 {
        let mut inline = || {
            let state = initialize();
            order
                .iter()
                .try_fold(0.0, |sum, &node| Ok(sum + score(&state, node, work)?))
        };
        return if worker_count(order.len(), workers) > 1 {
            catch_unwind(AssertUnwindSafe(inline)).unwrap_or_else(|_| invariant_failure())
        } else {
            inline()
        };
    }

    let next = AtomicUsize::new(0);
    let panicked = AtomicBool::new(false);
    let worker = || {
        let state = initialize();
        let mut finished = Vec::new();
        let mut charged = Work::new(u64::MAX);
        loop {
            let first = next.fetch_add(NODES_PER_CHUNK, Ordering::Relaxed);
            let Some(nodes) = order
                .get(first..first.saturating_add(NODES_PER_CHUNK).min(order.len()))
                .filter(|nodes| !nodes.is_empty())
            else {
                return finished;
            };
            let evaluate = || {
                let mut terms = Vec::with_capacity(nodes.len());
                for &node in nodes {
                    let used = charged.0.used();
                    let result = score(&state, node, &mut charged);
                    let failed = result.is_err();
                    terms.push((result, charged.0.used() - used));
                    if failed {
                        break;
                    }
                }
                terms
            };
            if let Ok(terms) = catch_unwind(AssertUnwindSafe(evaluate)) {
                finished.push((first, terms));
            } else {
                panicked.store(true, Ordering::Relaxed);
            }
        }
    };

    let mut chunks = thread::scope(|scope| {
        let helpers: Vec<_> = (0..helpers).map(|_| scope.spawn(worker)).collect();
        let mut chunks = catch_unwind(AssertUnwindSafe(worker)).unwrap_or_else(|_| {
            panicked.store(true, Ordering::Relaxed);
            Vec::new()
        });
        for helper in helpers {
            if let Ok(finished) = helper.join() {
                chunks.extend(finished);
            } else {
                panicked.store(true, Ordering::Relaxed);
            }
        }
        chunks
    });
    if panicked.load(Ordering::Relaxed) {
        invariant_failure();
    }
    chunks.sort_unstable_by_key(|(start, _)| *start);

    let mut sum = 0.0;
    for (result, units) in chunks.into_iter().flat_map(|(_, terms)| terms) {
        work.add(super::from_units(units)?)?;
        sum += result?;
    }
    Ok(sum)
}

fn invariant_failure() -> ! {
    resume_unwind(Box::new(WORKER_INVARIANT_FAILURE))
}

#[cfg(test)]
mod tests {
    use super::{helper_count, worker_count};

    #[test]
    fn edge_length_worker_count_matches_the_source_parallelism_limits() {
        for (nodes, processors, expected) in
            [(0, 8, 0), (10, 8, 1), (11, 0, 1), (100, 4, 4), (11, 32, 11)]
        {
            assert_eq!(worker_count(nodes, processors), expected);
        }
    }

    #[test]
    fn graph_edge_length_helper_limits_follow_source_chunks_and_work() {
        for (nodes, edges, workers, expected) in [
            (10, 500, 8, 0),
            (300, 300, 1, 0),
            (60, 60, 8, 0),
            (64, 64, 8, 1),
            (200, 200, 16, 4),
            (2000, 2000, 4, 3),
            (20, 900, 16, 2),
        ] {
            assert_eq!(helper_count(nodes, edges, workers), expected);
        }
    }
}
