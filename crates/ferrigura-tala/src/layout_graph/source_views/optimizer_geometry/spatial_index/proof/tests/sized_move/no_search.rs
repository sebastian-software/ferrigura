// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/move_stepped_test.go.

use super::*;
use crate::layout_graph::source_views::optimizer_geometry::{
    MovementInputError, candidate_motion::MovementChildRows, sized_move::MissingRawOrigin,
};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

mod scratch;

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct NoSearchReceipt {
    trial: usize,
    stepped: bool,
    done: bool,
    node: i64,
    carrier: bool,
    nil_child: i64,
    status: String,
    work: u64,
    moved: bool,
    exact: bool,
    score_level: u8,
    positions: Vec<String>,
}

#[test]
fn source_motion_without_search_matches_pinned_cases() {
    let trace = std::env::var_os("TALA_SOURCE_NO_SEARCH_TRACE").is_some();
    let mut rows = include_str!("no-search-receipts.jsonl").lines();
    let mut matched = 0;
    let mut raw_nil = 0;
    let mut raw_panic = 0;
    let mut mismatches = Vec::new();
    for done in [false, true] {
        for trial in 0..600 {
            let signal = || None;
            let cancellation = if done {
                Cancellation::Signal(&signal)
            } else {
                Cancellation::None
            };
            let mut case = fixture((15_000 + trial) as i64);
            let graph = &case.movement.graph;
            let node = graph.ordered_graph.nodes[case.movement.node].id;
            let nil_child = case
                .nil_parent
                .map_or(0, |slot| graph.ordered_graph.nodes[slot].id);
            let expected: [NoSearchReceipt; 2] =
                std::array::from_fn(|_| serde_json::from_str(rows.next().unwrap()).unwrap());
            for (stepped, row) in [false, true].into_iter().zip(&expected) {
                assert_eq!(
                    (trial, stepped, done, node, nil_child),
                    (row.trial, row.stepped, row.done, row.node, row.nil_child)
                );
            }
            let actual = case.run(trial, done, cancellation);
            raw_nil += usize::from(actual.nil_child != 0) * 2;
            raw_panic += usize::from(actual.status.starts_with("panic: ")) * 2;
            if trace {
                println!(
                    "TALA_SOURCE_NO_SEARCH_MOVE {}",
                    serde_json::to_string(&actual).unwrap()
                );
            }
            // Go's two calls run the same stepped algorithm at this boundary.
            // Compare one native execution with both stock results.
            for mut row in expected {
                row.stepped = false;
                if actual != row {
                    mismatches.push((format!("{actual:?}"), row));
                }
                matched += 1;
            }
        }
    }
    assert!(rows.next().is_none());
    assert_eq!((matched, raw_nil, raw_panic), (2400, 36, 20));
    assert!(
        mismatches.is_empty(),
        "{} failed no-search outcomes; first:
{:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(3)]
    );
}

struct Fixture {
    movement: MoveFixture,
    nil_parent: Option<usize>,
    view: ViewId,
}

impl Fixture {
    fn run(&mut self, trial: usize, done: bool, cancellation: Cancellation<'_>) -> NoSearchReceipt {
        let motion = &mut self.movement;
        let before = positions(&motion.graph);
        let original_identities = identities(&motion.graph);
        let view = self.view;
        let carrier = !motion.graph.optimizer_leaf(motion.node);
        let raw_children = movement_child_rows(&motion.graph, view, self.nil_parent);
        let nil_child = self
            .nil_parent
            .map_or(0, |node| motion.graph.ordered_graph.nodes[node].id);
        let mut index = OptimizerSpatialIndex::default();
        index.start_pass(cancellation);
        let mut setup =
            OptimizationWorkGuard::new(cancellation, "LocalOptimize", MAX_OPTIMIZATION_WORK_UNITS)
                .unwrap();
        index.rebuild(&motion.graph, view, &mut setup).unwrap();
        let mut work =
            OptimizationWorkGuard::new(cancellation, "LocalOptimize", motion.limit).unwrap();
        let mut scratch = SizedMoveScratch::default();
        scratch.use_raw_without_search(raw_children);
        let result = catch_unwind(AssertUnwindSafe(|| {
            scratch.move_best(
                &mut motion.graph,
                &mut index,
                SizedMoveRequest {
                    view,
                    node: motion.node,
                    abductions: None,
                    obstacles: &motion.obstacles,
                    fixed_origin: motion.floor,
                    must_improve: motion.must_improve,
                },
                &motion.candidates,
                cancellation.into(),
                &mut work,
            )
        }));
        let (status, moved, exact, score_level) = match result {
            Ok(Ok(outcome)) => (
                "ok",
                outcome.moved,
                outcome.exact,
                score_receipt(
                    outcome.current_score,
                    motion.graph.node_state[motion.node].top_left,
                )
                .0,
            ),
            Ok(Err(GuardedOptimizerError::Movement(MovementInputError::NilDescendant))) => {
                ("nil-descendant", false, false, 0)
            }
            Ok(Err(GuardedOptimizerError::Movement(
                MovementInputError::UnpositionedDescendant,
            ))) => ("unpositioned-descendant", false, false, 0),
            Ok(Err(error)) => (
                status_of(&error.into_layout_error(), false),
                false,
                false,
                0,
            ),
            Err(payload) if payload.is::<MissingRawOrigin>() => (
                "panic: runtime error: invalid memory address or nil pointer dereference",
                false,
                false,
                0,
            ),
            Err(payload) => resume_unwind(payload),
        };
        let after = positions(&motion.graph);
        if status != "ok" {
            assert_eq!(after, before, "trial {trial}: {status} rollback");
            assert_eq!(identities(&motion.graph), original_identities);
        }
        NoSearchReceipt {
            trial,
            stepped: false,
            done,
            node: motion.graph.ordered_graph.nodes[motion.node].id,
            carrier,
            nil_child,
            status: status.to_owned(),
            work: work.used(),
            moved,
            exact,
            score_level,
            positions: after,
        }
    }
}

fn identities(graph: &GraphArena) -> Vec<u64> {
    graph
        .node_state
        .iter()
        .map(|state| state.position_identity)
        .collect()
}

fn movement_child_rows(
    graph: &GraphArena,
    view: ViewId,
    nil_parent: Option<usize>,
) -> MovementChildRows {
    let mut rows = MovementChildRows::default();
    if let Some(node) = nil_parent {
        let children = graph.containers(view)[&Some(node)]
            .iter()
            .copied()
            .map(Some)
            .chain([None])
            .collect();
        rows.insert_container(view, node, children);
    }
    rows
}

fn fixture(seed: i64) -> Fixture {
    let mut rng = GoRand::new(seed);
    if rng.int31n(2) == 0 {
        let movement = sized_swap::with_done::fixture(seed);
        return Fixture {
            view: movement.graph.root(),
            movement,
            nil_parent: None,
        };
    }
    let unplaced = rng.int31n(6) == 0;
    let nil_child = rng.int31n(8) == 0;
    let (graph, view, nil_parent) = descendants::nested_graph_input(&mut rng, unplaced, nil_child);
    let top = &graph.view(view).nodes;
    let node = top[rng.int31n(top.len())];
    let origin = graph.node_state[node].top_left;
    let original = origin.unwrap_or(Point { x: 0.0, y: 0.0 });
    let round = |coordinate: f64, offset: usize| {
        let point = coordinate + f64::from(offset as i32 - 15) * 10.0;
        (point / 10.0).round() * 10.0
    };
    let mut candidates = Vec::new();
    let mut k = 0;
    while k < 3 + rng.int31n(40) {
        candidates.push(Point {
            x: round(original.x, rng.int31n(30)),
            y: round(original.y, rng.int31n(30)),
        });
        if rng.int31n(8) == 0
            && let Some(at) = origin
        {
            candidates.push(at);
        }
        k += 1;
    }
    let limit = match rng.int31n(3) {
        0 => rng.int31n(1500) as u64,
        1 => rng.int31n(30_000) as u64,
        _ => u64::MAX,
    };
    let must_improve = rng.int31n(2) == 0;
    Fixture {
        movement: MoveFixture {
            graph,
            node,
            original,
            floor: None,
            obstacles: Vec::new(),
            candidates,
            limit,
            after_search: false,
            median: 0.0,
            must_improve,
        },
        nil_parent,
        view,
    }
}
