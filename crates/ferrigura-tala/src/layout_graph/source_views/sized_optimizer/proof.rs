// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::source_views::sizeless_optimizer::proof::{Fixture, fixture};
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSizedPassInput {
    shape: Fixture,
    seed: i64,
    temperature: f64,
    limit: u64,
    cancel_at: usize,
    panic_at_cancel: bool,
    memo: bool,
    #[serde(default)]
    signal: bool,
    warm: bool,
    passes: usize,
    #[serde(default)]
    failure_pass: Option<usize>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct PassReceipt {
    result: &'static str,
    work: u64,
    transaction_work: i64,
    polls: usize,
    changed: bool,
    points: Vec<[f64; 2]>,
    backing: Vec<bool>,
    cache_preserved: bool,
    #[cfg(test)]
    #[serde(skip)]
    trial_changed: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    passes: Vec<PassReceipt>,
    next_random: String,
    memo_activity: [u64; 3],
}

/// Observe the actual native source sized pass using an isolated layout graph.
/// # Errors
/// Returns a graph or execution error if the probe arguments are invalid.
pub fn source_sized_pass_checkpoint(input: SourceSizedPassInput) -> Result<impl Serialize, Error> {
    run(input)
}

fn run(input: SourceSizedPassInput) -> Result<Receipt, Error> {
    let mut arena = fixture(input.shape)?;
    let view = arena.root();
    if matches!(input.shape, Fixture::Chain) {
        // The stock hardening fixture calls AddNodeUnchecked for these nodes.
        arena.containers_mut(view).remove(&None);
    }
    for state in &mut arena.node_state {
        if let Some(point) = &mut state.top_left {
            point.x *= 100.0;
            point.y *= 100.0;
        }
    }
    if matches!(input.shape, Fixture::Fixed) {
        let fixed = arena.view(view).nodes[0];
        arena.node_state[fixed].top_left = arena.ordered_graph.nodes[fixed].fixed_top_left;
    }
    if input.warm {
        arena
            .source_edge_length(
                view,
                crate::layout_graph::source_views::scoring::SourceEdgeLengthOptions::POSITIONED,
                Cancellation::None,
            )
            .map_err(crate::limits::WorkError::into_layout_error)?;
    }
    let (cache_key, cache_value) = cache_entry(input.warm);
    arena
        .view_mut(view)
        .edge_length_cache
        .insert(cache_key, cache_value);
    let origin = arena
        .prepare_sized_optimizer(view, None, &[], 0, Cancellation::None)
        .map_err(GuardedOptimizerError::into_layout_error)?;
    let mut optimizer = SourceSizedOptimizer::new(view, origin, input.memo);
    optimizer.scores.observation = Some(Default::default());
    let mut rng = GoRand::new(input.seed);
    let mut passes = Vec::with_capacity(input.passes);
    for index in 0..input.passes {
        let limit = if input.failure_pass == Some(index) {
            700
        } else {
            input.limit
        };
        passes.push(pass(&mut arena, &mut optimizer, &mut rng, &input, limit)?);
    }
    let activity = optimizer.scores.observation.unwrap_or_default();
    Ok(Receipt {
        passes,
        next_random: rng.int63().to_string(),
        memo_activity: [activity.lookups, activity.hits, activity.lower_bounds],
    })
}

fn pass(
    arena: &mut GraphArena,
    optimizer: &mut SourceSizedOptimizer,
    rng: &mut GoRand,
    input: &SourceSizedPassInput,
    limit: u64,
) -> Result<PassReceipt, Error> {
    let view = arena.root();
    let before: Vec<_> = arena
        .node_state
        .iter()
        .zip(&arena.ordered_graph.nodes)
        .map(|(state, node)| {
            (
                state.top_left,
                state.position_identity,
                [node.width, node.height],
            )
        })
        .collect();
    let costs = arena.view(view).routing_costs();
    let memo = arena.view(view).edge_length_cache.contents();
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        if polls.get() != input.cancel_at {
            return None;
        }
        assert!(!input.panic_at_cancel, "pilot sized trial");
        Some(CancelReason::Cancelled)
    };
    let cancellation = if input.signal {
        Cancellation::Signal(&poll)
    } else {
        Cancellation::Poll(&poll)
    };
    let mut used = 0;
    let mut transaction_work = 0;
    let options = SizedPassOptions {
        cache_checked_positions: true,
        temperature: input.temperature,
        abductions: None,
        obstacles: &[],
        cancellation,
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut tx = WorkGuard::new(cancellation, "LocalOptimizeTransactions", 1_000_000_000)?;
        let mut work = OptimizationWorkGuard::new(cancellation, "LocalOptimize", limit)?;
        let result = catch_unwind(AssertUnwindSafe(|| {
            optimizer.optimize_transaction(arena, options, rng, &mut tx, &mut work)
        }));
        used = work.used();
        transaction_work = tx.used();
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }));
    let (result, changed) = match result {
        Err(_) => ("panic", false),
        Ok(Ok(changed)) => ("ok", changed),
        Ok(Err(error)) => match error.into_layout_error() {
            Error::WorkLimit => ("limit", false),
            Error::Cancelled => ("canceled", false),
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
    if result != "ok" {
        assert!(
            arena
                .node_state
                .iter()
                .zip(&arena.ordered_graph.nodes)
                .zip(before)
                .all(
                    |((state, node), (point, identity, dimensions))| state.top_left == point
                        && state.position_identity == identity
                        && [node.width, node.height] == dimensions
                )
        );
        assert_eq!(arena.view(view).routing_costs(), costs);
        assert_eq!(arena.view(view).edge_length_cache.contents(), memo);
    }
    let (cache_key, cache_value) = cache_entry(input.warm);
    Ok(PassReceipt {
        result,
        work: used,
        transaction_work,
        polls: if input.signal { 0 } else { polls.get() },
        changed,
        points,
        backing,
        cache_preserved: arena.view(view).edge_length_cache.get(&cache_key) == Some(cache_value),
        #[cfg(test)]
        trial_changed: optimizer.movement.trial_changed,
    })
}

const fn cache_entry(warm: bool) -> (u64, f64) {
    if warm { (0x7f00a11, 73.5) } else { (42, 3.5) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> SourceSizedPassInput {
        SourceSizedPassInput {
            shape: Fixture::Chain,
            seed: 1,
            temperature: 0.0,
            limit: MAX_OPTIMIZATION_WORK_UNITS,
            cancel_at: 0,
            panic_at_cancel: false,
            memo: false,
            signal: false,
            warm: false,
            passes: 1,
            failure_pass: None,
        }
    }

    fn assert_original_geometry(pass: &PassReceipt) {
        assert_eq!(pass.points, [[0.0, 0.0], [200.0, 0.0], [400.0, 100.0]]);
        assert_eq!(pass.backing, [true; 3]);
        assert!(pass.cache_preserved);
    }

    #[test]
    fn sized_optimizer_low_limit_restores_exact_state() {
        let receipt = run(SourceSizedPassInput {
            limit: 2,
            ..chain()
        })
        .unwrap();
        let pass = &receipt.passes[0];
        assert_eq!(pass.result, "limit");
        assert!(!pass.trial_changed);
        assert_original_geometry(pass);
    }

    #[test]
    fn sized_optimizer_mid_mutation_panic_restores_exact_state() {
        let receipt = run(SourceSizedPassInput {
            cancel_at: 34,
            panic_at_cancel: true,
            warm: true,
            ..chain()
        })
        .unwrap();
        let pass = &receipt.passes[0];
        assert_eq!(pass.result, "panic");
        assert!(pass.trial_changed);
        assert_original_geometry(pass);
    }
    #[test]
    fn successful_source_optimizers_repeat_the_same_positions() {
        let sized = || run(SourceSizedPassInput { seed: 7, ..chain() }).unwrap();
        let first = sized();
        assert_eq!(first.passes[0].result, "ok");
        assert_eq!(first.passes[0].points, sized().passes[0].points);

        let sizeless = || {
            let input = serde_json::from_value(serde_json::json!({
                "shape": "chain",
                "seed": 7,
                "temperature": 0,
                "limit": MAX_OPTIMIZATION_WORK_UNITS,
                "cancelAt": 0,
                "panicAtCancel": false,
            }))
            .unwrap();
            let receipt =
                super::super::super::sizeless_optimizer::source_sizeless_pass_checkpoint(input)
                    .unwrap();
            serde_json::to_value(receipt).unwrap()
        };
        let first = sizeless();
        assert_eq!(first["result"], "ok");
        assert_eq!(first["points"], sizeless()["points"]);
    }

    #[test]
    fn signaled_sized_passes_reuse_both_full_and_lower_bound_scores() {
        let enabled = run(SourceSizedPassInput {
            memo: true,
            signal: true,
            passes: 8,
            warm: true,
            ..chain()
        })
        .unwrap();
        let disabled = run(SourceSizedPassInput {
            signal: true,
            passes: 8,
            warm: true,
            ..chain()
        })
        .unwrap();
        assert!(enabled.memo_activity[1] > 0);
        assert!(enabled.memo_activity[2] > 0);
        assert_eq!(disabled.memo_activity, [0; 3]);
        for (cached, plain) in enabled.passes.iter().zip(disabled.passes) {
            assert_eq!(cached.points, plain.points);
            assert_eq!(cached.result, plain.result);
            assert_eq!(cached.changed, plain.changed);
        }
        assert_eq!(enabled.next_random, disabled.next_random);
    }
    #[test]
    fn a_guard_refusal_invalidates_reused_scores_before_the_next_pass() {
        let receipt = run(SourceSizedPassInput {
            memo: true,
            signal: true,
            passes: 8,
            warm: true,
            failure_pass: Some(3),
            ..chain()
        })
        .unwrap();
        let before = &receipt.passes[2];
        let failed = &receipt.passes[3];
        assert_eq!(failed.result, "limit");
        assert_eq!(failed.points, before.points);
        assert_eq!(failed.backing, [true; 3]);
        assert!(failed.cache_preserved);
        assert_eq!(receipt.passes[4].result, "ok");
        assert!(receipt.memo_activity[1] > 0);
    }
}
