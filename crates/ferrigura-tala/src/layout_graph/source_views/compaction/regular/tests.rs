// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/moves_guard_test.go.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};

mod baselines;

const OPTIONS: RegularCompaction<'static> = RegularCompaction {
    axis: CompactionAxis::Horizontal,
    include_sizes: true,
    factor: 1.0,
    edge_abductions: None,
    move_work_limit: 0,
};

fn fixture() -> GraphArena {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../testdata/transitions.json")).unwrap();
    let case = cases
        .iter()
        .find(|case| case["name"] == "regular-sweep-source-descendant-move")
        .expect("upstream compaction guard fixture");
    let graph: TreePreprocessInput =
        serde_json::from_value(case["input"]["graph"].clone()).unwrap();
    let mut arena = source_fixture(&graph).unwrap();
    let view = arena.root();
    arena.view_mut(view).cell_size = case["input"]["cell"].as_f64().unwrap();
    arena
}

fn geometry(arena: &GraphArena) -> Vec<[u64; 4]> {
    arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&arena.node_state)
        .map(|(body, state)| {
            let point = state.top_left.unwrap();
            [
                point.x.to_bits(),
                point.y.to_bits(),
                body.width.to_bits(),
                body.height.to_bits(),
            ]
        })
        .collect()
}

fn compact(arena: &mut GraphArena, limit: u64) -> Result<(), Error> {
    let view = arena.root();
    arena.compact_source_layout_axis(
        view,
        RegularCompaction {
            move_work_limit: limit,
            ..OPTIONS
        },
        Cancellation::None,
        &mut GraphArena::score_source_compaction,
    )
}

fn first_sweep(arena: &mut GraphArena) -> (u64, bool) {
    let view = arena.root();
    let cancellation = Cancellation::None;
    let geometry = AxisGeometry {
        axis: OPTIONS.axis,
        include_sizes: true,
    };
    let behind = arena
        .compaction_visibility(view, geometry, cancellation)
        .unwrap();
    arena
        .inflate_compaction_axis(view, geometry, OPTIONS.factor, &behind, false)
        .unwrap();
    let options = ShiftOptions {
        geometry,
        factor: OPTIONS.factor,
        behind: &behind,
        edge_abductions: None,
        cancellation,
    };
    for _ in 0..20 {
        if !arena
            .shift_compaction_subgraphs(view, options, &mut GraphArena::score_source_compaction)
            .unwrap()
        {
            break;
        }
    }
    let mut work =
        OptimizationWorkGuard::new(cancellation, "CompactionMoves", MAX_OPTIMIZATION_WORK_UNITS)
            .unwrap();
    let changed = arena
        .compact_source_nodes(
            view,
            &NodeSweep {
                geometry,
                factor: OPTIONS.factor,
                behind: &behind,
                abductions: None,
                cancellation,
            },
            &mut work,
            &mut GraphArena::score_source_compaction,
        )
        .unwrap();
    (work.used(), changed)
}

#[test]
fn source_compaction_work_boundary_restores_accepted_moves_and_keeps_memo() {
    const MEMO_KEY: u64 = 0x41;
    const MEMO_COST: f64 = 123.5;
    let mut baseline = fixture();
    let before = geometry(&baseline);
    compact(&mut baseline, 0).unwrap();
    let accepted = geometry(&baseline);
    assert_ne!(before[1], accepted[1]);
    let root = baseline.root();
    assert_ne!(baseline.view(root).routing_costs().turn, 0.0);

    let (mut minimum, mut maximum) = (1, MAX_OPTIMIZATION_WORK_UNITS);
    while minimum < maximum {
        let middle = (minimum + maximum) / 2;
        match compact(&mut fixture(), middle) {
            Ok(()) => maximum = middle,
            Err(Error::WorkLimit) => minimum = middle + 1,
            Err(error) => panic!("unexpected source compaction failure at {middle}: {error}"),
        }
    }
    assert_eq!(minimum, 954);
    let mut exact = fixture();
    compact(&mut exact, minimum).unwrap();
    assert_eq!(geometry(&exact), accepted);

    let (first, changed) = first_sweep(&mut fixture());
    assert!(changed);
    assert!(minimum - 1 > first);

    let mut limited = fixture();
    let view = limited.root();
    let costs = limited.view(view).routing_costs();
    limited
        .view_mut(view)
        .edge_length_cache
        .insert(MEMO_KEY, MEMO_COST);
    assert_eq!(compact(&mut limited, minimum - 1), Err(Error::WorkLimit));
    assert_eq!(geometry(&limited), before);
    assert_eq!(limited.view(view).routing_costs(), costs);
    let memo = &limited.view(view).edge_length_cache;
    assert_eq!(memo.len(), 1);
    assert_eq!(memo.get(&MEMO_KEY), Some(MEMO_COST));
}

#[test]
fn compaction_without_superfluous_scores_takes_the_same_moves() {
    let run = |seed: usize, limit: u64, axis, cancellation: Cancellation<'_>| {
        let mut arena = fixture();
        let view = arena.root();
        for (index, state) in arena.node_state.iter_mut().enumerate() {
            let point = state.top_left.as_mut().unwrap();
            point.x += ((index * 7 + seed) % 5) as f64 * 130.0;
            point.y += ((index * 3 + seed / 5) % 4) as f64 * 90.0;
        }
        let mut scores = 0;
        let options = RegularCompaction {
            axis,
            move_work_limit: limit,
            ..OPTIONS
        };
        let result = (0..2).try_for_each(|_| {
            arena.compact_source_layout_axis(
                view,
                options,
                cancellation,
                &mut |arena: &mut GraphArena,
                      request: CompactionScoreRequest<'_>,
                      cancellation: Cancellation<'_>| {
                    scores += 1;
                    arena.score_source_compaction(request, cancellation)
                },
            )
        });
        let costs = arena.view(view).routing_costs();
        ((result, geometry(&arena), costs), scores)
    };
    let mut saved = 0;
    for seed in 0..8 {
        for axis in [CompactionAxis::Horizontal, CompactionAxis::Vertical] {
            for limit in [0, 200, 700] {
                let (plain, all) = run(seed, limit, axis, Cancellation::None);
                let (signaled, some) = run(seed, limit, axis, Cancellation::Signal(&|| None));
                assert_eq!(signaled, plain, "seed {seed} limit {limit}");
                assert!(some <= all);
                saved += all - some;
            }
        }
    }
    assert!(saved > 0);
}

#[test]
fn source_compaction_move_panic_restores_geometry_costs_and_memo() {
    const MEMO_KEY: u64 = 0x42;
    const MEMO_COST: f64 = 456.25;
    let mut arena = fixture();
    let view = arena.root();
    let before = geometry(&arena);
    let costs = arena.view(view).routing_costs();
    arena
        .view_mut(view)
        .edge_length_cache
        .insert(MEMO_KEY, MEMO_COST);
    let mut observed = false;
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.compact_source_layout_axis(
            view,
            OPTIONS,
            Cancellation::None,
            &mut |arena: &mut GraphArena,
                  request: CompactionScoreRequest<'_>,
                  cancellation: Cancellation<'_>| {
                if matches!(request.cost, CompactionCost::NodeEdgeLength { .. })
                    && geometry(arena) != before
                    && arena.view(view).routing_costs() != costs
                {
                    observed = true;
                    panic!("compaction move guard probe");
                }
                arena.score_source_compaction(request, cancellation)
            },
        )
    }));
    assert!(observed);
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"compaction move guard probe")
    );
    assert_eq!(geometry(&arena), before);
    assert_eq!(arena.view(view).routing_costs(), costs);
    let memo = &arena.view(view).edge_length_cache;
    assert_eq!(memo.len(), 1);
    assert_eq!(memo.get(&MEMO_KEY), Some(MEMO_COST));
}

#[test]
fn source_compaction_subgraph_snapshot_cancellation_restores_positions_and_costs() {
    use std::cell::Cell;

    use crate::layout_graph::source_views::{RoutingCosts, tests::arena};
    use crate::limits::CancelReason;

    fn emit(label: &str, point: Point, costs: RoutingCosts) {
        println!(
            "FERRIGURA_COMPACTION_SNAPSHOT {label} {:016x} {:016x} {:016x} {:016x} {:016x}",
            point.x.to_bits(),
            point.y.to_bits(),
            costs.crossing.to_bits(),
            costs.turn.to_bits(),
            costs.non_center_port.to_bits(),
        );
    }

    let mut graph = arena(4, &[[0, 1], [1, 3]]);
    let root = graph.root();
    graph.view_mut(root).nodes = vec![0, 1, 3];
    graph.view_mut(root).cell_size = 1.0;
    graph.containers_mut(root).clear();
    graph.containers_mut(root).insert(Some(1), vec![2]);
    graph.node_state[1].is_container = true;
    graph.ordered_graph.nodes[2].parent = Some(1);
    for (node, [x, y]) in [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [2.0, 1.0]]
        .into_iter()
        .enumerate()
    {
        graph.ordered_graph.nodes[node].width = 1.0;
        graph.ordered_graph.nodes[node].height = 1.0;
        graph.node_state[node].top_left = Some(Point { x, y });
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.target_arrow = false;
    }
    let positions = |graph: &GraphArena| {
        graph
            .node_state
            .iter()
            .map(|state| {
                let point = state.top_left.as_ref().unwrap();
                (*point, std::ptr::from_ref(point), state.position_identity)
            })
            .collect::<Vec<_>>()
    };
    let before = positions(&graph);
    let costs = graph.view(root).routing_costs();
    let snapshot_due = Cell::new(false);
    let observed = Cell::new(0);
    let cancel = || {
        if snapshot_due.get() {
            observed.set(observed.get() + 1);
            Some(CancelReason::Cancelled)
        } else {
            None
        }
    };
    let result = graph.compact_source_layout_axis(
        root,
        RegularCompaction {
            factor: 10.0,
            ..OPTIONS
        },
        Cancellation::Poll(&cancel),
        &mut |arena: &mut GraphArena,
              request: CompactionScoreRequest<'_>,
              cancellation: Cancellation<'_>| {
            assert!(matches!(
                request.cost,
                CompactionCost::EdgeLength {
                    include_sizes: true
                }
            ));
            let score = arena.score_source_compaction(request, cancellation)?;
            let moving = arena.node_state[1].top_left.unwrap();
            let active_costs = arena.view(root).routing_costs();
            assert_ne!(moving, before[1].0);
            assert_ne!(active_costs, costs);
            emit("attempt", moving, active_costs);
            snapshot_due.set(true);
            Ok(score)
        },
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(observed.get(), 1);
    assert_eq!(positions(&graph), before);
    assert_eq!(graph.view(root).routing_costs(), costs);
    emit("restored", graph.node_state[1].top_left.unwrap(), costs);
}

mod cancellation;

thread_local! {
    static CAPTURE_MOVE_START: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STARTING_MOVE: std::cell::RefCell<Option<Vec<[u64; 4]>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn observe_move_start(arena: &GraphArena) {
    if CAPTURE_MOVE_START.get() {
        STARTING_MOVE.with_borrow_mut(|start| {
            start.get_or_insert_with(|| geometry(arena));
        });
    }
}

struct MoveObservation;

impl MoveObservation {
    fn new() -> Self {
        assert!(!CAPTURE_MOVE_START.replace(true));
        Self
    }
}

impl Drop for MoveObservation {
    fn drop(&mut self) {
        CAPTURE_MOVE_START.set(false);
        STARTING_MOVE.with_borrow_mut(|start| *start = None);
    }
}

#[test]
fn original_compaction_move_cancel_and_unwind_restore_all_positions_and_cost_cache() {
    use crate::limits::{CancelReason, WorkError, WorkErrorKind};
    use std::cell::Cell;

    const CACHE_KEY: u64 = 0x43;
    const CACHE_COST: f64 = 789.75;
    const PANIC: &str = "compaction move mutation probe";

    fn emit(case: &str, boundary: &str, arena: &GraphArena) {
        for (record, state) in arena.ordered_graph.nodes.iter().zip(&arena.node_state) {
            let point = state.top_left.unwrap();
            println!(
                "FERRIGURA_COMPACTION_MOVE {case} {boundary} {} {:016x} {:016x}",
                record.id,
                point.x.to_bits(),
                point.y.to_bits()
            );
        }
    }

    for case in ["cancellation", "panic"] {
        let mut arena = fixture();
        let view = arena.root();
        let identity = |arena: &GraphArena| {
            arena
                .node_state
                .iter()
                .map(|state| {
                    (
                        state.top_left.as_ref().map(std::ptr::from_ref),
                        state.position_identity,
                    )
                })
                .collect::<Vec<_>>()
        };
        let before = (geometry(&arena), identity(&arena));
        let costs = arena.view(view).routing_costs();
        arena
            .view_mut(view)
            .edge_length_cache
            .insert(CACHE_KEY, CACHE_COST);
        let work = MoveObservation::new();
        let observed = Cell::new(false);
        let score_cancelled_at_source = Cell::new(false);
        let recovered = catch_unwind(AssertUnwindSafe(|| {
            arena.compact_source_layout_axis(
                view,
                OPTIONS,
                Cancellation::None,
                &mut |arena: &mut GraphArena,
                      request: CompactionScoreRequest<'_>,
                      cancellation: Cancellation<'_>| {
                    let moved = STARTING_MOVE.with_borrow(|before| {
                        before
                            .as_ref()
                            .is_some_and(|before| *before != geometry(arena))
                    });
                    if !moved || !matches!(request.cost, CompactionCost::NodeEdgeLength { .. }) {
                        return arena.score_source_compaction(request, cancellation);
                    }
                    observed.set(true);
                    emit(case, "trial", arena);
                    let fail = || {
                        if case == "panic" {
                            std::panic::panic_any(PANIC);
                        }
                        Some(CancelReason::Cancelled)
                    };
                    let result = arena.score_source_compaction(request, Cancellation::Poll(&fail));
                    score_cancelled_at_source.set(matches!(
                        result,
                        Err(GuardedOptimizerError::Scoring(WorkError {
                            location: "EdgeLength",
                            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
                        }))
                    ));
                    result
                },
            )
        }));
        assert!(observed.get());
        if case == "panic" {
            assert_eq!(recovered.unwrap_err().downcast_ref::<&str>(), Some(&PANIC));
        } else {
            assert_eq!(recovered.unwrap(), Err(Error::Cancelled));
            assert!(score_cancelled_at_source.get());
        }
        assert_eq!((geometry(&arena), identity(&arena)), before);
        assert_eq!(arena.view(view).routing_costs(), costs);
        assert_eq!(arena.view(view).edge_length_cache.len(), 1);
        assert_eq!(
            arena.view(view).edge_length_cache.get(&CACHE_KEY),
            Some(CACHE_COST)
        );
        emit(case, "restored", &arena);
        drop(work);
    }
}
