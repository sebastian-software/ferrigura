// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/candidate_movement_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, SequenceId, SequenceView, tests::arena,
};
use crate::limits::{CancelReason, Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

mod snapshot_reuse;

const MOVE: Point = Point { x: 100., y: 100. };

fn source_graph(count: usize) -> GraphArena {
    let mut graph = arena(count + 1, &[]);
    let view = graph.root();
    let root = &mut graph.ordered_graph.nodes[0];
    root.width = 1000.0;
    root.height = 1000.0;
    graph.containers_mut(view).insert(None, vec![0]);
    if count != 0 {
        graph
            .containers_mut(view)
            .insert(Some(0), (1..=count).collect());
        graph.node_state[0].is_container = true;
    }
    for (slot, state) in graph.node_state.iter_mut().enumerate() {
        let coordinate = slot.saturating_sub(1) as f64;
        state.top_left = Some(Point {
            x: coordinate,
            y: coordinate,
        });
        state.position_identity = 400 + slot as u64;
        if slot != 0 {
            graph.ordered_graph.nodes[slot].parent = Some(0);
        }
    }
    if count > 2 {
        graph.node_state[0].is_cluster_vessel = true;
        graph.cluster_records.push(ClusterView {
            vessel: Some(0),
            owner: Some(view),
            nodes: vec![1, 2].into(),
            ..ClusterView::default()
        });
        graph.sequence_records.push(SequenceView {
            vessel: Some(0),
            owner: Some(view),
            nodes: vec![1, 2].into(),
            ..SequenceView::default()
        });
        graph.clusters_mut(view).insert(0, ClusterId(0));
        graph.sequences_mut(view).insert(0, SequenceId(0));
        graph
            .containers_mut(view)
            .get_mut(&Some(0))
            .unwrap()
            .push(1);
        graph.containers_mut(view).insert(Some(1), vec![2]);
        graph.ordered_graph.nodes[2].parent = Some(1);
        graph.node_state[1].is_container = true;
    }
    graph
}

fn work(cancel: Cancellation<'_>, limit: u64) -> OptimizationWorkGuard<'_> {
    OptimizationWorkGuard::new(cancel, "test", limit).unwrap()
}

fn unlimited() -> OptimizationWorkGuard<'static> {
    work(Cancellation::None, MAX_OPTIMIZATION_WORK_UNITS)
}

fn hash(words: impl Iterator<Item = u64>) -> u64 {
    words.fold(0xcbf2_9ce4_8422_2325, |digest, word| {
        (digest ^ word).wrapping_mul(1_099_511_628_211)
    })
}

fn geometry(graph: &GraphArena) -> u64 {
    hash(graph.view(graph.root()).nodes.iter().flat_map(|&slot| {
        let point = graph.node_state[slot].top_left.unwrap();
        [
            graph.ordered_graph.nodes[slot].id as u64,
            point.x.to_bits(),
            point.y.to_bits(),
        ]
    }))
}

fn position_state(graph: &GraphArena) -> Vec<(u64, [u64; 2], [u64; 2])> {
    graph
        .view(graph.root())
        .nodes
        .iter()
        .map(|&slot| {
            let state = &graph.node_state[slot];
            let record = &graph.ordered_graph.nodes[slot];
            let point = state.top_left.unwrap();
            (
                state.position_identity,
                [point.x.to_bits(), point.y.to_bits()],
                [record.width.to_bits(), record.height.to_bits()],
            )
        })
        .collect()
}

fn capture_legacy_work(graph: &GraphArena, work: &mut OptimizationWorkGuard<'_>) {
    let descendants = if graph.optimizer_leaf(0) {
        Vec::new()
    } else {
        graph.optimizer_descendants(0, work).unwrap()
    };
    // The original single-root legacy setup snapshots the root plus all its
    // descendants. Its returned positions are unused in this success case.
    for _ in 0..=descendants.len() {
        work.step().unwrap();
    }
}

fn compare_receipts(modes: &[&str], actual: Vec<String>) {
    let pinned = include_str!("receipts.txt")
        .lines()
        .filter(|line| {
            line.split_once(' ')
                .is_some_and(|(mode, _)| modes.contains(&mode))
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, pinned);
    if std::env::var_os("TALA_CANDIDATE_MOVEMENT_TRACE").is_some() {
        for line in actual {
            println!("TALA_SOURCE_CANDIDATE_MOVEMENT {line}");
        }
    }
}

#[test]
fn cached_candidate_movement_matches_legacy_on_all_source_sizes() {
    let mut observed = Vec::new();
    for count in [0, 1, 128] {
        let mut legacy = source_graph(count);
        let mut candidate = source_graph(count);
        let mut legacy_work = unlimited();
        let mut candidate_work = unlimited();
        let mut movement = OptimizerCandidateMovement::default();
        capture_legacy_work(&legacy, &mut legacy_work);
        movement
            .capture(&candidate, 0, &mut candidate_work)
            .unwrap();
        assert_eq!(candidate_work.used(), legacy_work.used());
        assert_eq!(movement.positions.len(), count + 1);
        let order = hash(
            movement
                .positions
                .iter()
                .map(|entry| candidate.ordered_graph.nodes[entry.node].id as u64),
        );
        observed.push(format!(
            "capture {count} work={} descendants={} slots={} order={order:016x}",
            candidate_work.used(),
            movement.descendant_work,
            movement.positions.len()
        ));
        for (step, point) in [
            MOVE,
            MOVE,
            Point { x: -35.5, y: 9.25 },
            Point { x: 0., y: 0. },
        ]
        .into_iter()
        .enumerate()
        {
            legacy
                .optimizer_move_node_abs(0, point, &mut legacy_work)
                .unwrap();
            movement
                .move_abs(&mut candidate, point, &mut candidate_work)
                .unwrap();
            assert_eq!(position_state(&candidate), position_state(&legacy));
            assert_eq!(candidate_work.used(), legacy_work.used());
            observed.push(format!(
                "success {count}/{step} work={} geometry={:016x}",
                candidate_work.used(),
                geometry(&candidate)
            ));
        }
    }
    compare_receipts(&["capture", "success"], observed);
}

struct Trial {
    legacy: GraphArena,
    candidate: GraphArena,
    movement: OptimizerCandidateMovement,
}

struct Observation {
    used: u64,
    error: Option<Error>,
    before_restore: u64,
    after_restore: u64,
}

impl Trial {
    fn new(count: usize) -> Self {
        let legacy = source_graph(count);
        let candidate = source_graph(count);
        let mut movement = OptimizerCandidateMovement::default();
        movement.capture(&candidate, 0, &mut unlimited()).unwrap();
        Self {
            legacy,
            candidate,
            movement,
        }
    }

    fn move_once(
        &mut self,
        legacy_work: &mut OptimizationWorkGuard<'_>,
        candidate_work: &mut OptimizationWorkGuard<'_>,
    ) -> Observation {
        let original = position_state(&self.candidate);
        let position_addresses = |graph: &GraphArena| {
            graph
                .node_state
                .iter()
                .map(|state| std::ptr::from_ref(state.top_left.as_ref().unwrap()))
                .collect::<Vec<_>>()
        };
        let addresses = position_addresses(&self.candidate);
        let legacy_result = self.legacy.optimizer_move_node_abs(0, MOVE, legacy_work);
        let candidate_result = self
            .movement
            .move_abs(&mut self.candidate, MOVE, candidate_work)
            .map_err(GuardedOptimizerError::into_layout_error);
        assert_eq!(candidate_result, legacy_result);
        assert_eq!(candidate_work.used(), legacy_work.used());
        let before_restore = geometry(&self.candidate);
        if candidate_result.is_err() {
            self.movement.restore(&mut self.candidate);
            assert!(self.movement.exact(&self.candidate));
            assert_eq!(position_state(&self.candidate), original);
            assert_eq!(position_addresses(&self.candidate), addresses);
        }
        assert_eq!(
            position_state(&self.candidate),
            position_state(&self.legacy)
        );
        Observation {
            used: candidate_work.used(),
            error: candidate_result.err(),
            before_restore,
            after_restore: geometry(&self.candidate),
        }
    }
}

impl Observation {
    fn trace(&self, mode: &str, index: u64, polls: usize, remaining: usize) -> String {
        let status = match self.error {
            None => "ok",
            Some(Error::WorkLimit) => "limit",
            Some(Error::Cancelled) => "canceled",
            ref error => panic!("unexpected candidate outcome {error:?}"),
        };
        format!(
            "{mode} {index} work={} status={status} polls={polls} remaining={remaining} pre={:016x} post={:016x}",
            self.used, self.before_restore, self.after_restore
        )
    }
}

#[test]
fn cached_candidate_movement_preserves_every_original_work_limit() {
    let setup = Trial::new(12);
    let full_work =
        setup.movement.descendant_work + 2 * (setup.movement.positions.len() - 1) as u64;
    assert_eq!(full_work, 54);
    let observed = (0..=full_work)
        .map(|limit| {
            let mut trial = Trial::new(12);
            let result = trial.move_once(
                &mut work(Cancellation::None, limit),
                &mut work(Cancellation::None, limit),
            );
            assert_eq!(
                result.error,
                (limit != full_work).then_some(Error::WorkLimit)
            );
            assert_eq!(result.used, limit);
            result.trace("budget", limit, 0, 0)
        })
        .collect();
    compare_receipts(&["budget"], observed);
}

struct Poll {
    remaining: Cell<usize>,
    calls: Cell<usize>,
}

impl Poll {
    fn after(remaining: usize) -> Self {
        Self {
            remaining: Cell::new(remaining),
            calls: Cell::new(0),
        }
    }

    fn check(&self) -> Option<CancelReason> {
        self.calls.set(self.calls.get() + 1);
        let left = self.remaining.get();
        if left == 0 {
            return Some(CancelReason::Cancelled);
        }
        self.remaining.set(left - 1);
        None
    }
}

#[test]
fn cached_candidate_movement_preserves_every_original_cancel_poll() {
    let observed = (1..=12)
        .map(|cancel_at| {
            let mut trial = Trial::new(128);
            let legacy = Poll::after(cancel_at);
            let candidate = Poll::after(cancel_at);
            let legacy_poll = || legacy.check();
            let candidate_poll = || candidate.check();
            let result = trial.move_once(
                &mut work(
                    Cancellation::Poll(&legacy_poll),
                    MAX_OPTIMIZATION_WORK_UNITS,
                ),
                &mut work(
                    Cancellation::Poll(&candidate_poll),
                    MAX_OPTIMIZATION_WORK_UNITS,
                ),
            );
            assert_eq!(candidate.remaining.get(), legacy.remaining.get());
            assert_eq!(candidate.calls.get(), legacy.calls.get());
            result.trace(
                "poll",
                cancel_at as u64,
                candidate.calls.get(),
                candidate.remaining.get(),
            )
        })
        .collect();
    compare_receipts(&["poll"], observed);
}

#[test]
fn movement_buffers_survive_repeated_queries_and_restore_on_callback_failure() {
    let mut scratch = OptimizerMoveScratch::default();
    let mut graph = source_graph(32);
    let original = position_state(&graph);
    let pair = [0, 31];
    let mut addresses = None;
    for call in 0..3 {
        let mut guard = unlimited();
        let trial = scratch.swap(&mut graph, pair, &mut guard, true, |arena, _| {
            assert_ne!(position_state(arena), original);
            if call == 1 {
                return Err(Error::InvalidGraph.into());
            }
            Ok(())
        });
        assert_eq!(trial.is_err(), call == 1);
        assert_eq!(position_state(&graph), original);
        let current = (
            scratch.swapped.as_ptr(),
            scratch.moved.as_ptr(),
            scratch.descendants.pending.as_ptr(),
            scratch.descendants.descendants.as_ptr(),
        );
        if let Some(previous) = addresses.replace(current) {
            assert_eq!(current, previous);
        }
    }
}
