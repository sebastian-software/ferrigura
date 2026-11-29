// SPDX-License-Identifier: MPL-2.0
// Source cases: D2 b463ea5, internal/placement/{auxiliary_score_cancellation,moves_guard}_test.go.

use std::cell::Cell;

use super::{super::*, geometry};
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, OptimizationErrorKind};

#[test]
fn source_move_keeps_column_and_symmetry_cancellation_locations() {
    for (case, table, successful_polls) in [("column crossing", true, 4), ("symmetry", false, 5)] {
        let mut graph = move_fixture(table, false);
        let observation = move_with_cancel(
            &mut graph,
            &[Point { x: 50.0, y: 50.0 }],
            false,
            successful_polls,
        );
        let expected = WorkError {
            location: "EdgeLength",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        };
        assert_eq!(observation.error, GuardedOptimizerError::Scoring(expected));
        assert_eq!(observation.polls, successful_polls + 1);
        assert_eq!(observation.work, 15);
        assert_eq!(
            geometry(&graph),
            [[50.0, 50.0, 10.0, 10.0], [50.1, 50.1, 1.0, 1.0]].map(|body| body.map(f64::to_bits))
        );
        let mut scores = vec![
            CompactionCost::NodeEdgeLength {
                include_sizes: true,
            },
            CompactionCost::ColumnCrossing,
        ];
        if !table {
            scores.push(CompactionCost::NodeSymmetry);
        }
        assert_eq!(observation.scores, scores);
        emit(case, &observation, &graph);
    }
}

#[test]
fn source_move_keeps_work_guard_cancellation_location() {
    let mut graph = move_fixture(false, true);
    let original = geometry(&graph);
    let observation = move_with_cancel(&mut graph, &[Point { x: 0.0, y: 0.0 }], true, 1);
    let expected = OptimizationError {
        location: "CompactionMoves",
        kind: OptimizationErrorKind::Cancelled(CancelReason::Cancelled),
    };
    assert_eq!(observation.error, GuardedOptimizerError::Work(expected));
    assert_eq!(observation.polls, 2);
    assert_eq!(observation.work, 0);
    assert!(observation.scores.is_empty());
    assert_eq!(geometry(&graph), original);
    emit("optimization work", &observation, &graph);
}

fn move_fixture(table: bool, with_anchor: bool) -> GraphArena {
    let mut graph = if with_anchor {
        arena(3, &[[0, 2]])
    } else {
        arena(2, &[])
    };
    let view = graph.root();
    graph.node_state[0].is_container = true;
    graph.ordered_graph.nodes[0].children.push(1);
    graph.ordered_graph.nodes[1].parent = Some(0);
    graph.ordered_graph.nodes[1].width = 1.0;
    graph.ordered_graph.nodes[1].height = 1.0;
    let origin = if with_anchor { 1.0 } else { 0.1 };
    graph.node_state[1].top_left = Some(Point {
        x: origin,
        y: origin,
    });
    graph.containers_mut(view).insert(Some(0), vec![1]);
    if with_anchor {
        graph.node_state[2].top_left = Some(Point { x: 100.0, y: 0.0 });
        graph.ordered_graph.edges[0].target_arrow = false;
        graph.containers_mut(view).insert(None, vec![0, 2]);
        graph.view_mut(view).cell_size = 10.0;
    } else {
        graph.containers_mut(view).insert(None, vec![0]);
        if table {
            graph.set_source_shape_type(0, "sql_table");
            graph.set_source_num_columns(0, 1);
        }
        graph.compute_cell_size(view);
    }
    graph
}

struct Observation {
    error: GuardedOptimizerError,
    work: u64,
    polls: usize,
    scores: Vec<CompactionCost>,
}

fn move_with_cancel(
    graph: &mut GraphArena,
    candidates: &[Point],
    guard_only: bool,
    successful_polls: usize,
) -> Observation {
    let view = graph.root();
    let polls = Cell::new(0);
    let cancel = || {
        let already_checked = polls.get();
        polls.set(already_checked + 1);
        (already_checked >= successful_polls).then_some(CancelReason::Cancelled)
    };
    let signal = Cancellation::Poll(&cancel);
    let mut work =
        OptimizationWorkGuard::new(signal, "CompactionMoves", MAX_OPTIMIZATION_WORK_UNITS).unwrap();
    let sweep = NodeSweep {
        geometry: AxisGeometry {
            axis: CompactionAxis::Horizontal,
            include_sizes: true,
        },
        factor: 1.0,
        behind: &[],
        abductions: None,
        cancellation: if guard_only {
            Cancellation::None
        } else {
            signal
        },
    };
    let mut scores = Vec::new();
    let error = graph
        .move_source_compaction_node(
            view,
            0,
            candidates,
            &sweep,
            &mut work,
            &mut |arena: &mut GraphArena,
                  request: CompactionScoreRequest<'_>,
                  cancellation: Cancellation<'_>| {
                scores.push(request.cost);
                arena.score_source_compaction(request, cancellation)
            },
        )
        .unwrap_err();
    Observation {
        error,
        work: work.used(),
        polls: polls.get(),
        scores,
    }
}

fn emit(case: &str, observation: &Observation, graph: &GraphArena) {
    let message = match &observation.error {
        GuardedOptimizerError::Scoring(error) => error.to_string(),
        GuardedOptimizerError::Work(error) => error.to_string(),
        GuardedOptimizerError::Graph(error) => error.to_string(),
        GuardedOptimizerError::Movement(_) => Error::InvalidGraph.to_string(),
    };
    let geometry: Vec<_> = geometry(graph)
        .into_iter()
        .map(|body| body.map(|bits| format!("{bits:016x}")))
        .collect();
    println!(
        "TALA_SOURCE_COMPACTION_CANCEL {}",
        serde_json::json!([case, message, observation.polls, observation.work, geometry])
    );
}
