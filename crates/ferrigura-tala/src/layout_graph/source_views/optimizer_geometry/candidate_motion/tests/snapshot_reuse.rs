// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/snapshot_reuse_test.go.

use super::*;
use crate::fast_hash::FastHashSet;

fn reference_positions(
    graph: &GraphArena,
    roots: &[usize],
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Vec<PositionSnapshot>, Error> {
    let all_leaves = roots.iter().all(|&root| graph.optimizer_leaf(root));
    let mut seen = FastHashSet::default();
    let mut positions = Vec::new();
    for &root in roots {
        let descendants = if all_leaves {
            Vec::new()
        } else {
            graph.optimizer_descendants(root, work)?
        };
        for slot in std::iter::once(root).chain(descendants) {
            if seen.insert(slot) {
                work.step().map_err(OptimizationError::into_layout_error)?;
                positions.push(PositionSnapshot::capture(graph, slot));
            }
        }
    }
    Ok(positions)
}

fn snapshot_words(graph: &GraphArena, position: &PositionSnapshot) -> [u64; 4] {
    let point = position.origin.unwrap();
    [
        graph.ordered_graph.nodes[position.node].id as u64,
        point.x.to_bits(),
        point.y.to_bits(),
        u64::from(position.identity == graph.node_state[position.node].position_identity),
    ]
}

fn words(graph: &GraphArena, positions: &[PositionSnapshot]) -> Vec<[u64; 4]> {
    positions
        .iter()
        .map(|position| snapshot_words(graph, position))
        .collect()
}

fn position_addresses(graph: &GraphArena) -> Vec<*const Point> {
    graph
        .node_state
        .iter()
        .map(|state| std::ptr::from_ref(state.top_left.as_ref().unwrap()))
        .collect()
}

struct Matrix {
    rows: usize,
    digest: u64,
}

impl Default for Matrix {
    fn default() -> Self {
        Self {
            rows: 0,
            digest: 0xcbf2_9ce4_8422_2325,
        }
    }
}

impl Matrix {
    fn record(
        &mut self,
        graph: &GraphArena,
        at: usize,
        limit: u64,
        work: &OptimizationWorkGuard<'_>,
        poll: &Poll,
        response: &Result<&[PositionSnapshot], Error>,
    ) {
        let (error, positions): (u64, &[PositionSnapshot]) = match response {
            Ok(positions) => (0, positions),
            Err(Error::WorkLimit) => (1, &[]),
            Err(Error::Cancelled) => (2, &[]),
            Err(other) => panic!("unexpected snapshot matrix error: {other:?}"),
        };
        let row = [
            at as u64,
            limit,
            work.used(),
            poll.remaining.get() as u64,
            error,
            positions.len() as u64,
        ];
        self.digest = row
            .into_iter()
            .chain(
                positions
                    .iter()
                    .flat_map(|position| snapshot_words(graph, position)),
            )
            .fold(self.digest, |digest, word| {
                (digest ^ word).wrapping_mul(1_099_511_628_211)
            });
        self.rows += 1;
    }

    fn trace(&self, mode: &str, node_count: usize) -> String {
        format!(
            "{mode} {node_count} rows={} digest={:016x}",
            self.rows, self.digest
        )
    }
}

fn compare_snapshot_observations(mode: &str, mut observed: Vec<String>) {
    let expected = include_str!("snapshot-receipts.txt")
        .lines()
        .filter(|line| line.split_once(' ').is_some_and(|(kind, _)| mode == kind))
        .collect::<Vec<_>>();
    observed.sort();
    assert_eq!(observed, expected);
    if std::env::var_os("TALA_SNAPSHOT_REUSE_TRACE").is_some() {
        for line in observed {
            println!("TALA_SOURCE_SNAPSHOT_REUSE {line}");
        }
    }
}

#[test]
fn optimizer_single_root_snapshots_match_reference_at_every_original_boundary() {
    let mut observed = Vec::new();
    for count in [0, 1, 12, 128] {
        let graph = source_graph(count);
        let original = position_state(&graph);
        let addresses = position_addresses(&graph);
        let mut matrix = Matrix::default();
        for cancel_at in 1..=15 {
            for limit in [0, 1, 2, 4, 12, 40, 128, MAX_OPTIMIZATION_WORK_UNITS] {
                let actual_poll = Poll::after(cancel_at);
                let reference_poll = Poll::after(cancel_at);
                let actual_check = || actual_poll.check();
                let reference_check = || reference_poll.check();
                let mut actual_work = work(Cancellation::Poll(&actual_check), limit);
                let mut reference_work = work(Cancellation::Poll(&reference_check), limit);
                let mut cached = OptimizerCandidateMovement::default();
                let actual = cached
                    .capture(&graph, 0, &mut actual_work)
                    .map(|()| cached.positions.as_slice())
                    .map_err(GuardedOptimizerError::into_layout_error);
                let reference = reference_positions(&graph, &[0], &mut reference_work);
                assert_eq!(actual.as_ref().err(), reference.as_ref().err());
                if let (Ok(actual), Ok(reference)) = (&actual, &reference) {
                    assert_eq!(words(&graph, actual), words(&graph, reference));
                }
                assert_eq!(actual_work.used(), reference_work.used());
                assert_eq!(actual_poll.remaining.get(), reference_poll.remaining.get());
                assert_eq!(actual_poll.calls.get(), reference_poll.calls.get());
                assert_eq!(position_state(&graph), original);
                assert_eq!(position_addresses(&graph), addresses);
                matrix.record(
                    &graph,
                    cancel_at,
                    limit,
                    &actual_work,
                    &actual_poll,
                    &actual,
                );
            }
        }
        observed.push(matrix.trace("capture", count));
    }
    compare_snapshot_observations("capture", observed);
}

fn reference_swap(
    graph: &mut GraphArena,
    pair: [usize; 2],
    work: &mut OptimizationWorkGuard<'_>,
    mut callback: impl FnMut(&GraphArena),
) -> Result<(), Error> {
    let original = reference_positions(graph, &pair, work)?;
    let result = graph.optimizer_swap_positions(pair, work, false, |trial, _| {
        callback(trial);
        Ok(())
    });
    for snapshot in original {
        snapshot.restore(graph);
    }
    result.map_err(GuardedOptimizerError::into_layout_error)
}

#[test]
fn optimizer_speculative_swap_matches_original_double_snapshot() {
    let mut observed = Vec::new();
    let mut scratch = OptimizerMoveScratch::default();
    for count in [1, 12, 128] {
        let mut graph = source_graph(count);
        let original = position_state(&graph);
        let addresses = position_addresses(&graph);
        let mut matrix = Matrix::default();
        for cancel_at in 1..=30 {
            for limit in [0, 1, 2, 10, 128, 512, 1024, MAX_OPTIMIZATION_WORK_UNITS] {
                let actual_poll = Poll::after(cancel_at);
                let reference_poll = Poll::after(cancel_at);
                let actual_check = || actual_poll.check();
                let reference_check = || reference_poll.check();
                let mut actual_work = work(Cancellation::Poll(&actual_check), limit);
                let mut reference_work = work(Cancellation::Poll(&reference_check), limit);
                let mut actual = Vec::new();
                let mut reference = Vec::new();
                let pair = [0, count];
                let actual_result = scratch
                    .swap(&mut graph, pair, &mut actual_work, true, |trial, _| {
                        actual = reference_positions(trial, &[0], &mut unlimited()).unwrap();
                        Ok(())
                    })
                    .map_err(GuardedOptimizerError::into_layout_error);
                assert_eq!(position_state(&graph), original);
                assert_eq!(position_addresses(&graph), addresses);
                let reference_result =
                    reference_swap(&mut graph, pair, &mut reference_work, |trial| {
                        reference = reference_positions(trial, &[0], &mut unlimited()).unwrap();
                    });
                assert_eq!(position_state(&graph), original);
                assert_eq!(position_addresses(&graph), addresses);
                assert_eq!(actual_result, reference_result);
                assert_eq!(words(&graph, &actual), words(&graph, &reference));
                assert_eq!(actual_work.used(), reference_work.used());
                assert_eq!(actual_poll.remaining.get(), reference_poll.remaining.get());
                assert_eq!(actual_poll.calls.get(), reference_poll.calls.get());
                matrix.record(
                    &graph,
                    cancel_at,
                    limit,
                    &actual_work,
                    &actual_poll,
                    &actual_result.map(|()| actual.as_slice()),
                );
            }
        }
        observed.push(matrix.trace("swap", count));
    }
    compare_snapshot_observations("swap", observed);
}

#[test]
fn optimizer_speculative_swap_restores_original_state_after_callback_failure() {
    let mut observed = Vec::new();
    for panic_callback in [false, true] {
        let mut graph = source_graph(12);
        let original = position_state(&graph);
        let addresses = position_addresses(&graph);
        let mut during = None;
        let mut work = unlimited();
        let failure = GuardedOptimizerError::Graph(Error::InvalidGraph);
        let response = catch_unwind(AssertUnwindSafe(|| {
            graph.optimizer_swap_positions([0, 1], &mut work, true, |trial, _| {
                trial.node_state[0].top_left.as_mut().unwrap().x += 100.;
                during = Some(geometry(trial));
                assert!(!panic_callback, "callback failure");
                Err(GuardedOptimizerError::Graph(Error::InvalidGraph))
            })
        }));
        let mode = if panic_callback {
            let panic = response.expect_err("callback must unwind");
            assert_eq!(panic.downcast_ref::<&str>(), Some(&"callback failure"));
            "panic"
        } else {
            assert_eq!(response.unwrap(), Err(failure));
            "error"
        };
        assert_eq!(position_state(&graph), original);
        assert_eq!(position_addresses(&graph), addresses);
        observed.push(format!(
            "callback {mode} work={} during={:016x} restored={:016x}",
            work.used(),
            during.expect("callback reached"),
            geometry(&graph)
        ));
    }
    compare_snapshot_observations("callback", observed);
}
