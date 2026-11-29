// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_search3_test.go.

use super::*;
use crate::layout_graph::source_views::tests::arena;

#[test]
fn source_counted_move_and_swap_with_signal_match_pinned_stepped() {
    let trace = std::env::var_os("TALA_SOURCE_SWAP_TRACE").is_some();
    let mut rows = include_str!("../with-done-receipts.jsonl").lines();
    let mut mismatches = Vec::new();
    let mut moves = 0;
    let mut candidates = 0;
    let mut reused = 0;
    for trial in 0..1200 {
        let seed = (7000 + trial) as i64;
        let signal = || None;
        for fast in [true, false] {
            let cancellation = if fast {
                Cancellation::Signal(&signal)
            } else {
                Cancellation::None
            };
            let actual = run_swap(trial, fast, seed, fixture(seed), cancellation);
            if trace {
                println!(
                    "TALA_SOURCE_SIZED_SWAP {}",
                    serde_json::to_string(&actual).unwrap()
                );
            }
            let expected: SwapReceipt = serde_json::from_str(rows.next().unwrap()).unwrap();
            moves += usize::from(fast && actual.moved);
            candidates += usize::from(fast && actual.candidate != 0);
            reused += usize::from(fast && actual.reused);
            if actual != expected {
                mismatches.push((actual, expected));
            }
        }
    }
    assert!(rows.next().is_none());
    assert!(moves > 0 && candidates > 0 && reused > 0);
    assert!(
        mismatches.is_empty(),
        "{} move and swap receipts differ; first:\n{:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(3)]
    );
}

pub(in super::super) fn fixture(seed: i64) -> MoveFixture {
    let mut rng = GoRand::new(seed);
    let mut cell = [5.0, 10.0, 20.0][rng.int31n(3)];
    let (mut graph, count) = if rng.int31n(3) == 0 {
        cell = 20.0;
        let count = 3 + rng.int31n(8);
        (row_graph(&mut rng, count, cell), count)
    } else {
        let count = 2 + rng.int31n(14);
        (spacing_graph(&mut rng, count, cell), count)
    };
    for state in &mut graph.node_state {
        state
            .top_left
            .get_or_insert_with(|| random_point(&mut rng, 50, 10.0, -150.0));
    }
    let node = rng.int31n(count);
    let floor = (rng.int31n(5) == 0).then(|| random_point(&mut rng, 30, 10.0, -200.0));
    let obstacles = if rng.int31n(3) == 0 {
        let origin = random_point(&mut rng, 40, 10.0, -100.0);
        vec![Obstacle {
            x: origin.x,
            y: origin.y,
            width: 80.0,
            height: 60.0,
        }]
    } else {
        Vec::new()
    };
    let negative_zero = rng.int31n(5) == 0;
    let at = graph.node_state[node].top_left.as_mut().unwrap();
    if negative_zero {
        at.x = 0.0;
    }
    let original = *at;
    let round =
        |value: f64, offset: i32| ((value + f64::from(offset) * cell) / cell).round() * cell;
    let spread = 4 + rng.int31n(20);
    let mut candidates = Vec::new();
    let mut k = 0;
    while k < 3 + rng.int31n(50) {
        candidates.push(Point {
            x: round(original.x, rng.int31n(2 * spread) as i32 - spread as i32),
            y: round(original.y, rng.int31n(2 * spread) as i32 - spread as i32),
        });
        if rng.int31n(8) == 0 {
            candidates.push(original);
        }
        if negative_zero && rng.int31n(4) == 0 {
            candidates.push(Point {
                x: -0.0,
                y: original.y,
            });
        }
        if rng.int31n(10) == 0 && candidates.len() > 1 {
            candidates.push(candidates[rng.int31n(candidates.len() - 1)]);
        }
        k += 1;
    }
    let limit = match rng.int31n(4) {
        0 => rng.int31n(4000) as u64,
        1 => rng.int31n(40_000) as u64,
        _ => u64::MAX,
    };
    let median = round(original.x, rng.int31n(10) as i32 - 5);
    let must_improve = rng.int31n(2) == 0;
    let after_search = rng.int31n(2) == 0;
    MoveFixture {
        graph,
        node,
        original,
        floor,
        obstacles,
        candidates,
        limit,
        after_search,
        median,
        must_improve,
    }
}

fn row_graph(rng: &mut GoRand, count: usize, gap: f64) -> GraphArena {
    let mut x = (rng.int31n(10) * 20) as f64 - 100.0;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let width = (40 + 20 * rng.int31n(2)) as f64;
        rows.push((Point { x, y: 0.0 }, width));
        x += width + gap;
    }
    let mut edges = Vec::new();
    for from in 0..count {
        for to in from + 2..count {
            if rng.int31n(3) == 0 {
                edges.push([from, to]);
            }
        }
    }
    let mut graph = arena(count, &edges);
    let view = graph.root();
    // Go row fixtures append graph members without populating Containers[nil].
    graph.containers_mut(view).remove(&None);
    graph.ordered_graph.roots.clear();
    graph.view_mut(view).cell_size = gap;
    for (slot, (at, width)) in rows.into_iter().enumerate() {
        let node = &mut graph.ordered_graph.nodes[slot];
        node.width = width;
        node.height = 40.0;
        graph.node_state[slot].top_left = Some(at);
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.target_arrow = false;
        edge.id = 0;
        edge.min_width = 0.0;
        edge.min_height = 0.0;
    }
    graph
}

mod current_records;
