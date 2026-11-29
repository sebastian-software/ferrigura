// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use super::*;
use crate::layout_graph::source_views::optimizer_geometry::sized_swap::{
    SizedSwapRequest, SizedSwapScratch,
};

pub(super) mod with_done;

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SwapReceipt {
    trial: usize,
    fast: bool,
    moved: bool,
    move_status: String,
    move_work: u64,
    swap_status: String,
    candidate: i64,
    reused: bool,
    work: u64,
    next_random: String,
    positions: Vec<String>,
}

#[test]
fn source_swap_search_after_move_matches_pinned_fresh() {
    let trace = std::env::var_os("TALA_SOURCE_SWAP_TRACE").is_some();
    let mut rows = include_str!("../sized-swap-receipts.jsonl").lines();
    let mut mismatches = Vec::new();
    let mut reuses = 0;
    let mut failures = 0;
    for trial in 0..500 {
        let fast = run_swap_fixture(trial, true);
        let stepped = run_swap_fixture(trial, false);
        assert_eq!(
            fast.move_status, stepped.move_status,
            "trial {trial}: move error"
        );
        assert_eq!(
            fast.move_work, stepped.move_work,
            "trial {trial}: move work"
        );
        assert_eq!(fast.moved, stepped.moved, "trial {trial}: moved");
        assert_eq!(
            fast.swap_status, stepped.swap_status,
            "trial {trial}: swap error"
        );
        assert_eq!(
            fast.candidate, stepped.candidate,
            "trial {trial}: candidate"
        );
        assert_eq!(fast.work, stepped.work, "trial {trial}: total work");
        assert_eq!(
            fast.next_random, stepped.next_random,
            "trial {trial}: random state"
        );
        assert_eq!(
            fast.positions, stepped.positions,
            "trial {trial}: trial rollback"
        );
        reuses += usize::from(fast.reused);
        failures += usize::from(
            fast.move_status.ends_with("-budget") || fast.swap_status.ends_with("-budget"),
        );
        for actual in [fast, stepped] {
            if trace {
                println!(
                    "TALA_SOURCE_SIZED_SWAP {}",
                    serde_json::to_string(&actual).unwrap()
                );
            }
            let expected: SwapReceipt = serde_json::from_str(rows.next().unwrap()).unwrap();
            if actual != expected {
                mismatches.push((actual, expected));
            }
        }
    }
    assert!(rows.next().is_none());
    assert!(reuses > 0 && failures > 0);
    assert!(
        mismatches.is_empty(),
        "{} receipt differences; first:\n{:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(3)]
    );
}

fn run_swap_fixture(trial: usize, fast: bool) -> SwapReceipt {
    let seed = (5000 + trial) as i64;
    run_swap(
        trial,
        fast,
        seed,
        swap_move_fixture(seed),
        Cancellation::None,
    )
}

fn run_swap(
    trial: usize,
    fast: bool,
    seed: i64,
    mut fixture: MoveFixture,
    cancellation: Cancellation<'_>,
) -> SwapReceipt {
    let view = fixture.graph.root();
    let mut index = fixture.index_with_cancellation(cancellation);
    let mut work =
        OptimizationWorkGuard::new(cancellation, "LocalOptimize", fixture.limit).unwrap();
    let before = positions(&fixture.graph);
    let search = if fixture.after_search {
        fixture.search(&mut index, fast, &mut work)
    } else {
        Ok(0)
    };
    let motion = search
        .map_err(|error| status_of(&error, true))
        .and_then(|_| {
            fixture
                .move_best_with_cancellation(&mut index, fast, cancellation, &mut work)
                .map_err(|error| status_of(&error, false))
        });
    let move_work = work.used();
    let mut swap_status = "skipped";
    let mut candidate = 0;
    let mut reused = false;
    let mut rng = GoRand::new(seed);
    let mut moved = false;
    let move_status = match motion {
        Err(status) => status,
        Ok(outcome) => {
            moved = outcome.moved;
            if !moved {
                let before_swap = positions(&fixture.graph);
                let current = outcome.current_score;
                reused = fast
                    && score_receipt(current, fixture.graph.node_state[fixture.node].top_left).0
                        != 0;
                let result = SizedSwapScratch::default()
                    .best_candidate(
                        &mut fixture.graph,
                        &mut index,
                        SizedSwapRequest {
                            view,
                            node: fixture.node,
                            abductions: None,
                            current: if reused { current } else { None },
                        },
                        &mut rng,
                        cancellation.into(),
                        &mut work,
                    )
                    .map_err(GuardedOptimizerError::into_layout_error);
                assert_eq!(
                    positions(&fixture.graph),
                    before_swap,
                    "trial {trial}: swap is speculative"
                );
                swap_status = match result {
                    Ok(slot) => {
                        candidate =
                            slot.map_or(0, |slot| fixture.graph.ordered_graph.nodes[slot].id);
                        "ok"
                    }
                    Err(Error::WorkLimit) => "swap-budget",
                    Err(error) => panic!("trial {trial}: unexpected swap error: {error}"),
                };
            }
            "ok"
        }
    };
    let after = positions(&fixture.graph);
    if !moved {
        assert_eq!(after, before, "trial {trial}: node move rollback");
    }
    SwapReceipt {
        trial,
        fast,
        moved,
        move_status: move_status.to_owned(),
        move_work,
        swap_status: swap_status.to_owned(),
        candidate,
        reused,
        work: work.used(),
        next_random: rng.int63().to_string(),
        positions: after,
    }
}

fn swap_move_fixture(seed: i64) -> MoveFixture {
    let mut rng = GoRand::new(seed);
    let (graph, node, original, cell) = positioned_fixture(&mut rng, 10);
    let round =
        |value: f64, offset: i32| ((value + f64::from(offset) * cell) / cell).round() * cell;
    let mut candidates = Vec::new();
    let mut k = 0;
    while k < 3 + rng.int31n(20) {
        candidates.push(Point {
            x: round(original.x, rng.int31n(10) as i32 - 5),
            y: round(original.y, rng.int31n(10) as i32 - 5),
        });
        k += 1;
    }
    if rng.int31n(2) == 0 {
        candidates.push(original);
    }
    let must_improve = rng.int31n(2) == 0;
    let limit = if rng.int31n(3) == 0 {
        rng.int31n(3000) as u64
    } else {
        u64::MAX
    };
    MoveFixture {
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
    }
}
