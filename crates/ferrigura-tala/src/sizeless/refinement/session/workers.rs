// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length_fanout,graph}.go.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::super::Work;
use crate::Error;

const MIN_PARALLEL_WORK: usize = 128;
const WORK_PER_HELPER: usize = 96;
const NODES_PER_CHUNK: usize = 8;

pub(in crate::sizeless::refinement) fn available_workers(nodes: usize, edges: usize) -> usize {
    if nodes > 10 && nodes.saturating_add(edges) >= MIN_PARALLEL_WORK {
        thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    } else {
        1
    }
}

pub(in crate::sizeless::refinement) fn helper_count(
    nodes: usize,
    edges: usize,
    workers: usize,
) -> usize {
    let work = nodes.saturating_add(edges);
    if nodes <= 10 || workers <= 1 || work < MIN_PARALLEL_WORK {
        return 0;
    }
    (work / WORK_PER_HELPER)
        .min(workers - 1)
        .min(nodes.div_ceil(NODES_PER_CHUNK) - 1)
}

pub(in crate::sizeless::refinement) fn sum_node_terms(
    order: &[usize],
    edges: usize,
    workers: usize,
    work: &mut Work,
    score: impl Fn(usize, &mut Work) -> Result<f64, Error> + Sync,
) -> Result<f64, Error> {
    let helpers = helper_count(order.len(), edges, workers);
    if helpers == 0 {
        return order
            .iter()
            .try_fold(0.0, |sum, &node| Ok(sum + score(node, work)?));
    }

    let next = AtomicUsize::new(0);
    let worker = || {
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
            let ordered = nodes
                .iter()
                .map(|&node| {
                    let used = charged.0.used();
                    let result = score(node, &mut charged);
                    let charged_here = charged.0.used() - used;
                    (result, charged_here)
                })
                .collect::<Vec<_>>();
            finished.push((first, ordered));
        }
    };
    let mut chunks = thread::scope(|scope| {
        let helpers: Vec<_> = (0..helpers).map(|_| scope.spawn(worker)).collect();
        let mut chunks = worker();
        for helper in helpers {
            let chunk = helper.join().map_err(|_| Error::InvalidGraph)?;
            chunks.extend(chunk);
        }
        Ok::<_, Error>(chunks)
    })?;
    chunks.sort_unstable_by_key(|(start, _)| *start);

    let mut sum = 0.0;
    for (result, units) in chunks.into_iter().flat_map(|(_, terms)| terms) {
        work.add(super::from_units(units)?)?;
        sum += result?;
    }
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::helper_count;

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
