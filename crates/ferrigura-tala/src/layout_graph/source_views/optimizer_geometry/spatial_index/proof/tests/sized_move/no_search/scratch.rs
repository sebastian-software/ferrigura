// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_search3_test.go.

use super::*;
use crate::layout_graph::source_views::optimizer_geometry::candidate_motion::{
    OptimizerCandidateMovement, OptimizerMoveScratch, PositionSnapshot,
};

#[derive(Debug, PartialEq, Serialize)]
struct Snapshot {
    node: i64,
    point: String,
    retained: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    trial: usize,
    operation: usize,
    kind: usize,
    work: u64,
    status: &'static str,
    descendants: Vec<i64>,
    snapshots: Vec<Snapshot>,
    descendant_work: u64,
    inside: Vec<String>,
    positions: Vec<String>,
    retained: bool,
}

#[derive(Clone, Copy)]
struct Operation {
    trial: usize,
    ordinal: usize,
    kind: usize,
    pair: [usize; 2],
    limit: u64,
    delta: [f64; 2],
    choices: Choice,
}

#[derive(Clone, Copy)]
enum Choice {
    Nodes(usize),
    Callback(bool),
    Neither,
}

impl Operation {
    fn draw(trial: usize, ordinal: usize, rng: &mut GoRand, count: usize) -> Self {
        let kind = rng.int31n(5);
        let pair = [rng.int31n(count), rng.int31n(count)];
        let limit = if rng.int31n(3) == 0 {
            rng.int31n(40) as u64
        } else {
            u64::MAX
        };
        let delta = std::array::from_fn(|_| f64::from(rng.int31n(9) as i32 - 4) * 10.0);
        let choices = match kind {
            1 => Choice::Nodes(1 + rng.int31n(2)),
            4 => Choice::Callback(rng.int31n(4) == 0),
            _ => Choice::Neither,
        };
        Self {
            trial,
            ordinal,
            kind,
            pair,
            limit,
            delta,
            choices,
        }
    }

    fn run(
        self,
        graph: &mut GraphArena,
        scratch: &mut OptimizerMoveScratch,
        candidate: &mut OptimizerCandidateMovement,
    ) -> Option<Row> {
        let mut row = Row {
            trial: self.trial,
            operation: self.ordinal,
            kind: self.kind,
            work: 0,
            status: "ok",
            descendants: Vec::new(),
            snapshots: Vec::new(),
            descendant_work: 0,
            inside: Vec::new(),
            positions: Vec::new(),
            retained: false,
        };
        let before = position_identities(graph);
        let [node, _] = self.pair;
        let mut work =
            OptimizationWorkGuard::new(Cancellation::None, "LocalOptimize", self.limit).unwrap();
        let result = match (self.kind, self.choices) {
            (0, Choice::Neither) => {
                scratch
                    .collect_descendants(graph, node, &mut work)
                    .map(|children| {
                        row.descendants = children
                            .iter()
                            .map(|&child| graph.ordered_graph.nodes[child].id)
                            .collect();
                    })
            }
            (1, Choice::Nodes(count)) => scratch
                .capture_positions(graph, &self.pair[..count], &mut work)
                .map(|()| row.snapshots = snapshots(graph, scratch.captured())),
            (2, Choice::Neither) => candidate.capture(graph, node, &mut work).map(|()| {
                let (captured, descendant_work) = candidate.captured();
                row.snapshots = snapshots(graph, captured);
                row.descendant_work = descendant_work;
            }),
            (3, Choice::Neither) => {
                let current = graph.node_state[node].top_left?;
                let [dx, dy] = self.delta;
                scratch.move_abs(
                    graph,
                    node,
                    Point {
                        x: current.x + dx,
                        y: current.y + dy,
                    },
                    &mut work,
                )
            }
            (4, Choice::Callback(fail)) => {
                let outside = positions(graph);
                let swap = scratch.swap(graph, self.pair, &mut work, true, |trial, _| {
                    row.inside = positions(trial);
                    if fail {
                        Err(Error::UnsupportedGraph.into())
                    } else {
                        Ok(())
                    }
                });
                assert_eq!(positions(graph), outside);
                swap
            }
            _ => unreachable!("source operation draws a matching choice"),
        };
        row.status = match result {
            Ok(()) => "ok",
            Err(GuardedOptimizerError::Movement(error)) => match error {
                MovementInputError::NilDescendant => "nil-descendant",
                MovementInputError::UnpositionedDescendant => "unpositioned-descendant",
                MovementInputError::UnpositionedNode => "unpositioned-node",
                MovementInputError::UnpositionedSwap => "unpositioned-swap",
            },
            Err(error) => match error.into_layout_error() {
                Error::UnsupportedGraph => "callback",
                Error::WorkLimit => "budget",
                error => panic!("unrecognized optimizer movement error {error:?}"),
            },
        };
        row.work = work.used();
        row.positions = positions(graph);
        row.retained = position_identities(graph) == before;
        Some(row)
    }
}

fn position_identities(graph: &GraphArena) -> Vec<(u64, Option<*const Point>)> {
    graph
        .node_state
        .iter()
        .map(|state| {
            (
                state.position_identity,
                state.top_left.as_ref().map(std::ptr::from_ref),
            )
        })
        .collect()
}

fn snapshots(graph: &GraphArena, stored: &[PositionSnapshot]) -> Vec<Snapshot> {
    stored
        .iter()
        .map(|saved| {
            let state = &graph.node_state[saved.node];
            Snapshot {
                node: graph.ordered_graph.nodes[saved.node].id,
                point: saved.origin.map_or_else(
                    || "-".to_owned(),
                    |point| format!("{:016x}/{:016x}", point.x.to_bits(), point.y.to_bits()),
                ),
                retained: state.position_identity == saved.identity
                    && state.top_left.is_some() == saved.origin.is_some(),
            }
        })
        .collect()
}

fn raw_fixture(seed: i64) -> (GoRand, GraphArena, ViewId, Option<usize>) {
    let mut rng = GoRand::new(seed);
    let unplaced = rng.int31n(6) == 0;
    let raw_nil = rng.int31n(8) == 0;
    let (mut graph, view, nil_parent) =
        descendants::nested_graph_input(&mut rng, unplaced, raw_nil);
    for (slot, state) in graph.node_state.iter_mut().enumerate() {
        state.position_identity = slot as u64 + 1;
    }
    (rng, graph, view, nil_parent)
}

#[test]
fn source_move_scratch_matches_allocating_helpers() {
    let trace = std::env::var_os("TALA_SOURCE_MOVE_SCRATCH_TRACE").is_some();
    let mut scratch = OptimizerMoveScratch::default();
    let mut candidate = OptimizerCandidateMovement::default();
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut rows = 0;
    let mut failures = 0;
    let mut nil_children = 0;
    for trial in 0..400 {
        let seed = 1300 + trial as i64;
        let (mut rng, mut reused, view, nil_parent) = raw_fixture(seed);
        let (_, mut allocated, _, _) = raw_fixture(seed);
        scratch.set_source_children(movement_child_rows(&reused, view, nil_parent));
        candidate.set_source_children(movement_child_rows(&reused, view, nil_parent));
        for ordinal in 0..12 {
            let operation = Operation::draw(trial, ordinal, &mut rng, reused.node_state.len());
            let actual = operation.run(&mut reused, &mut scratch, &mut candidate);
            let mut fresh = OptimizerMoveScratch::default();
            let mut fresh_candidate = OptimizerCandidateMovement::default();
            fresh.set_source_children(movement_child_rows(&allocated, view, nil_parent));
            fresh_candidate.set_source_children(movement_child_rows(&allocated, view, nil_parent));
            let expected = operation.run(&mut allocated, &mut fresh, &mut fresh_candidate);
            assert_eq!(actual, expected, "trial {trial}, operation {ordinal}");
            let Some(row) = actual else {
                continue;
            };
            assert!(row.retained);
            rows += 1;
            failures += usize::from(!matches!(row.status, "ok" | "callback"));
            nil_children += usize::from(row.status == "nil-descendant");
            let encoded = serde_json::to_string(&row).unwrap();
            for byte in encoded.bytes().chain(*b"\n") {
                digest = (digest ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
            }
            if trace {
                println!("TALA_SOURCE_MOVE_SCRATCH {encoded}");
            }
        }
    }
    let summary = format!("{rows} {failures} {nil_children} {digest:016x}");
    assert_eq!(summary, include_str!("move-scratch-receipts.txt").trim());
}

#[test]
fn source_optimizer_preserves_shared_point_during_translation_and_rollback() {
    use crate::layout_graph::source_views::tests::arena;

    let mut graph = arena(4, &[]);
    let view = graph.root();
    let points = [[2.0, 3.0], [2.0, 3.0], [10.0, 12.0], [9.0, 11.0]];
    for (slot, (state, [x, y])) in graph.node_state.iter_mut().zip(points).enumerate() {
        state.top_left = Some(Point { x, y });
        state.position_identity = slot as u64 + 1;
        state.shared_top_left = (slot < 2).then_some((0, state.position_identity));
    }
    let identities = position_identities(&graph);
    let emit = |stage, graph: &GraphArena, work: &OptimizationWorkGuard<'_>| {
        let retained = position_identities(graph)
            .iter()
            .zip(&identities)
            .enumerate()
            .map(|(slot, (actual, original))| {
                actual == original
                    && graph.node_state[slot].position_alias() == (slot < 2).then_some(0)
            })
            .collect::<Vec<_>>();
        assert!(retained.iter().all(|retained| *retained));
        println!(
            "TALA_SOURCE_MOVE_POINT_ALIAS {}",
            serde_json::json!([stage, work.used(), positions(graph), retained])
        );
    };
    let mut work = super::work(u64::MAX);
    graph
        .optimizer_move_node_abs(0, Point { x: 6.0, y: 7.0 }, &mut work)
        .unwrap();
    assert_eq!(graph.node_state[0].top_left, graph.node_state[1].top_left);
    emit("translate", &graph, &work);

    let mut work = super::work(u64::MAX);
    let before = positions(&graph);
    let result = graph.optimizer_swap_positions([0, 2], &mut work, true, |trial, work| {
        assert_eq!(trial.node_state[0].top_left, trial.node_state[1].top_left);
        emit("swap-inside", trial, work);
        let first = &mut trial.node_state[0];
        first.top_left = Some(Point { x: 91.0, y: 88.0 });
        first.position_identity += 1;
        first.shared_top_left = None;
        trial.translate_node_position(1, Point { x: 4.0, y: 0.0 })?;
        Err(Error::UnsupportedGraph.into())
    });
    assert_eq!(result, Err(Error::UnsupportedGraph.into()));
    assert_eq!(positions(&graph), before);
    emit("swap-rollback", &graph, &work);

    graph.node_state[0].is_container = true;
    graph.ordered_graph.nodes[3].parent = Some(0);
    graph.containers_mut(view).insert(Some(0), vec![3]);
    let mut work = super::work(3);
    assert_eq!(
        graph.optimizer_move_node_abs(0, Point { x: 30.0, y: 35.0 }, &mut work),
        Err(Error::WorkLimit)
    );
    assert_eq!(positions(&graph), before);
    emit("budget-rollback", &graph, &work);
}
