// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::LayoutGraph;
use crate::limits::{CancelReason, OptimizationErrorKind};
use crate::{Edge, Graph, Node};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::layout_graph::source_views) enum Fixture {
    Chain,
    Two,
    Nested,
    Fixed,
    Near,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSizelessPassInput {
    shape: Fixture,
    seed: i64,
    temperature: f64,
    limit: u64,
    cancel_at: usize,
    panic_at_cancel: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    result: &'static str,
    work: u64,
    polls: usize,
    points: Vec<[f64; 2]>,
    backing: Vec<bool>,
    occupied: Vec<i64>,
    occupied_count: usize,
    cache_preserved: bool,
    next_random: String,
    #[cfg(test)]
    #[serde(skip)]
    trial_changed: bool,
}

/// Runs the native source optimizer against the isolated pass fixture.
/// # Errors
/// Returns a graph or execution error if a requested probe is invalid.
pub fn source_sizeless_pass_checkpoint(
    input: SourceSizelessPassInput,
) -> Result<impl Serialize, Error> {
    run(input)
}

fn run(input: SourceSizelessPassInput) -> Result<Receipt, Error> {
    let mut arena = fixture(input.shape)?;
    let view = arena.root();
    arena.view_mut(view).edge_length_cache.insert(42, 3.5);
    let before: Vec<_> = arena
        .node_state
        .iter()
        .map(|state| (state.top_left, state.position_identity))
        .collect();
    let mut optimizer = SourceSizelessOptimizer::new(&arena, view, Cancellation::None)
        .map_err(GuardedOptimizerError::into_layout_error)?;
    let mut rng = GoRand::new(input.seed);
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        if polls.get() != input.cancel_at {
            return None;
        }
        assert!(!input.panic_at_cancel, "pilot sizeless trial");
        Some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let mut used = 0;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut work =
            OptimizationWorkGuard::new(cancellation, "sizelessOptimizer.optimize", input.limit)?;
        let result = catch_unwind(AssertUnwindSafe(|| {
            optimizer.optimize_transaction(
                &mut arena,
                input.temperature,
                &mut rng,
                cancellation,
                &mut work,
            )
        }));
        used = work.used();
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }));
    let result = match result {
        Err(_) => "panic",
        Ok(Ok(())) => "ok",
        Ok(Err(GuardedOptimizerError::Work(error)))
            if matches!(error.kind, OptimizationErrorKind::Cancelled(_)) =>
        {
            "passCanceled"
        }
        Ok(Err(GuardedOptimizerError::Scoring(error)))
            if matches!(error.kind, WorkErrorKind::Cancelled(_)) =>
        {
            "scoreCanceled"
        }
        Ok(Err(error)) => match error.into_layout_error() {
            Error::WorkLimit => "limit",
            Error::Cancelled => "passCanceled",
            error => return Err(error),
        },
    };
    let mut authored: Vec<_> = (0..arena.node_state.len()).collect();
    authored.sort_unstable_by_key(|&slot| arena.ordered_graph.nodes[slot].input_index);
    let points = authored
        .iter()
        .map(|&slot| {
            let point = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
            Ok([point.x, point.y])
        })
        .collect::<Result<_, Error>>()?;
    let backing = authored
        .iter()
        .map(|&slot| arena.node_state[slot].position_identity == before[slot].1)
        .collect();
    let occupied = arena
        .view(view)
        .nodes
        .iter()
        .map(|&node| {
            arena.node_state[node]
                .top_left
                .and_then(|point| optimizer.occupied.get(point))
                .map_or(-1, |slot| {
                    i64::try_from(arena.ordered_graph.nodes[slot].input_index).unwrap()
                })
        })
        .collect();
    if result != "ok" {
        assert!(
            arena
                .node_state
                .iter()
                .zip(before)
                .all(|(state, (point, identity))| state.top_left == point
                    && state.position_identity == identity)
        );
    }
    Ok(Receipt {
        result,
        work: used,
        polls: polls.get(),
        points,
        backing,
        occupied,
        occupied_count: optimizer.occupied.len(),
        cache_preserved: arena.view(view).edge_length_cache.get(&42) == Some(3.5),
        next_random: rng.int63().to_string(),
        #[cfg(test)]
        trial_changed: optimizer.trial_changed,
    })
}

pub(in crate::layout_graph::source_views) fn fixture(shape: Fixture) -> Result<GraphArena, Error> {
    let points = match shape {
        Fixture::Chain => &[[0.0, 0.0], [2.0, 0.0], [4.0, 1.0]][..],
        Fixture::Nested => &[[0.0, 0.0], [2.0, 0.0], [4.0, 1.0], [1.0, 3.0]][..],
        _ => &[[0.0, 0.0], [2.0, 0.0]][..],
    };
    let edges = match shape {
        Fixture::Chain | Fixture::Nested => &[[0, 1], [1, 2]][..],
        Fixture::Near => &[][..],
        _ => &[[0, 1]][..],
    };
    let nested = matches!(shape, Fixture::Nested);
    let graph = Graph {
        direction: None,
        nodes: (0..points.len())
            .map(|slot| Node {
                id: slot.to_string(),
                parent_id: (nested && slot == 3).then(|| "0".to_owned()),
                direction: None,
                is_group: nested && slot == 0,
                shape: "rect".into(),
                width: 50.0,
                height: 50.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .iter()
            .enumerate()
            .map(|(index, &[from, to])| Edge {
                id: format!("e{index}"),
                source: from.to_string(),
                target: to.to_string(),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let layout = LayoutGraph::translate(&graph)?;
    let mut arena = GraphArena::from_layout_graph(layout);
    // The source arena fixture stores ordered authored slots even when a parent
    // would change adapter DFS order.
    let slots: Vec<_> = (0..points.len())
        .map(|input| {
            arena
                .ordered_graph
                .nodes
                .iter()
                .position(|node| node.input_index == input)
                .ok_or(Error::InvalidGraph)
        })
        .collect::<Result<_, _>>()?;
    let view = arena.root();
    arena.view_mut(view).nodes = slots
        .iter()
        .copied()
        .filter(|&slot| !(nested && arena.ordered_graph.nodes[slot].input_index == 3))
        .collect();
    for (index, (&slot, &[x, y])) in slots.iter().zip(points).enumerate() {
        arena.ordered_graph.nodes[slot].id = i64::try_from(index + 1).unwrap();
        arena.node_state[slot].position_identity = u64::try_from(index + 1).unwrap();
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    if matches!(shape, Fixture::Fixed) {
        arena.ordered_graph.nodes[slots[0]].fixed_top_left = Some(Point { x: -50.0, y: -20.0 });
    }
    if matches!(shape, Fixture::Near) {
        arena.node_state[slots[0]].nears.insert(slots[1]);
        arena.node_state[slots[1]].nears.insert(slots[0]);
    }
    arena.compute_cell_size(view);
    Ok(arena)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_optimize_moves_only_the_unfixed_center_and_is_idempotent() {
        use crate::layout_graph::source_views::tests::arena;

        let mut graph = arena(5, &[[0, 4], [1, 4], [2, 4], [3, 4]]);
        let view = graph.root();
        graph.containers_mut(view).clear();
        for (node, [x, y]) in [[1.0, 0.0], [0.0, 1.0], [1.0, 2.0], [2.0, 1.0], [0.0, 0.0]]
            .into_iter()
            .enumerate()
        {
            let point = Point { x, y };
            graph.node_state[node].top_left = Some(point);
            graph.ordered_graph.nodes[node].fixed_top_left = (node < 4).then_some(point);
        }
        for edge in &mut graph.ordered_graph.edges {
            edge.target_arrow = false;
        }
        graph.compute_cell_size(view);
        let cancellation = Cancellation::None;
        let mut rng = GoRand::new(1);
        let mut optimizer = SourceSizelessOptimizer::new(&graph, view, cancellation).unwrap();
        for pass in 1..=2 {
            optimizer
                .optimize(&mut graph, 0.0, &mut rng, cancellation)
                .unwrap();
            let positions = graph
                .node_state
                .iter()
                .map(|record| record.top_left.unwrap())
                .map(|point| [point.x, point.y])
                .collect::<Vec<_>>();
            assert_eq!(
                positions,
                [[1.0, 0.0], [0.0, 1.0], [1.0, 2.0], [2.0, 1.0], [1.0, 1.0]]
            );
            for (&node, [x, y]) in graph.view(view).nodes.iter().zip(positions) {
                println!(
                    "FERRIGURA_SIZELESS_CENTER {pass} {} {:016x} {:016x}",
                    graph.ordered_graph.nodes[node].id,
                    x.to_bits(),
                    y.to_bits()
                );
            }
        }
    }

    fn verify_chain_rollback(receipt: &Receipt) {
        assert_eq!(receipt.points, [[0.0, 0.0], [2.0, 0.0], [4.0, 1.0]]);
        assert_eq!(receipt.backing, [true; 3]);
        assert_eq!(receipt.occupied, [0, 1, 2]);
        assert_eq!(receipt.occupied_count, 3);
        assert!(receipt.cache_preserved);
    }

    #[test]
    fn sizeless_optimizer_low_limit_restores_exact_state() {
        let receipt = run(SourceSizelessPassInput {
            shape: Fixture::Chain,
            seed: 1,
            temperature: 0.0,
            limit: 2,
            cancel_at: 0,
            panic_at_cancel: false,
        })
        .unwrap();
        assert_eq!((receipt.result, receipt.work), ("limit", 2));
        assert!(!receipt.trial_changed);
        assert_eq!(receipt.next_random, "5577006791947779410");
        verify_chain_rollback(&receipt);
    }

    #[test]
    fn sizeless_optimizer_mid_mutation_cancellation_restores_exact_state() {
        let receipt = run(SourceSizelessPassInput {
            shape: Fixture::Chain,
            seed: 1,
            temperature: 0.0,
            limit: MAX_OPTIMIZATION_WORK_UNITS,
            cancel_at: 5,
            panic_at_cancel: false,
        })
        .unwrap();
        assert_eq!(
            (receipt.result, receipt.work, receipt.polls),
            ("scoreCanceled", 49, 5)
        );
        assert!(receipt.trial_changed);
        assert_eq!(receipt.next_random, "1443635317331776148");
        verify_chain_rollback(&receipt);
    }

    #[test]
    fn sizeless_optimizer_mid_mutation_panic_restores_exact_state() {
        let receipt = run(SourceSizelessPassInput {
            shape: Fixture::Chain,
            seed: 1,
            temperature: 0.0,
            limit: MAX_OPTIMIZATION_WORK_UNITS,
            cancel_at: 5,
            panic_at_cancel: true,
        })
        .unwrap();
        assert_eq!(
            (receipt.result, receipt.work, receipt.polls),
            ("panic", 49, 5)
        );
        assert!(receipt.trial_changed);
        assert_eq!(receipt.next_random, "1443635317331776148");
        verify_chain_rollback(&receipt);
    }

    #[test]
    fn sizeless_optimizer_keeps_occupancy_after_entry_cancellation() {
        let receipt = run(SourceSizelessPassInput {
            shape: Fixture::Two,
            seed: 1,
            temperature: 0.0,
            limit: MAX_OPTIMIZATION_WORK_UNITS,
            cancel_at: 1,
            panic_at_cancel: false,
        })
        .unwrap();
        assert_eq!(
            (receipt.result, receipt.work, receipt.polls),
            ("passCanceled", 0, 1)
        );
        assert_eq!(receipt.points, [[0.0, 0.0], [2.0, 0.0]]);
        assert_eq!(receipt.occupied, [0, 1]);
        assert_eq!(receipt.occupied_count, 2);
    }
}
