// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::{
    HerdSide, LayoutGraph,
    source_views::{HerdAssignment, HerdId, HerdOrientation},
};

#[derive(Deserialize)]
pub struct SourceSizedMatrixInput {
    seed: i64,
    graph: String,
    nodes: Vec<SourceNode>,
    plan: Vec<Pass>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SourceNode {
    node: i64,
    margin: [f64; 4],
    loop_offsets: Option<[Option<f64>; 9]>,
    herd: Option<(u8, f64)>,
}

#[derive(Deserialize)]
struct Pass {
    temperature: f64,
    limit: u64,
    external: Option<External>,
}

#[derive(Deserialize)]
struct External {
    mode: ExternalMode,
    #[serde(rename = "move")]
    moved: Option<(i64, f64, f64)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ExternalMode {
    Compare,
    Invalidate,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Matrix {
    passes: Vec<PassOutcome>,
    memo_activity: [u64; 3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PassOutcome {
    status: &'static str,
    changed: bool,
    work: u64,
    transaction_work: i64,
    points: Vec<[String; 2]>,
    next_random: String,
}

/// Runs all guarded optimizer passes in a stock Go source memo scenario.
/// # Errors
/// Returns an error if the supplied pinned graph fixture cannot be replayed.
pub fn source_sized_memo_matrix(input: SourceSizedMatrixInput) -> Result<impl Serialize, Error> {
    [true, false]
        .map(|enabled| run(&input, enabled))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
}

fn run(input: &SourceSizedMatrixInput, enabled: bool) -> Result<Matrix, Error> {
    let (mut arena, slots) = load_source_fixture(&input.graph, &input.nodes)?;
    let view = arena.root();
    let origin = arena
        .prepare_sized_optimizer(view, None, &[], 0, Cancellation::None)
        .map_err(GuardedOptimizerError::into_layout_error)?;
    let mut optimizer = SourceSizedOptimizer::new(view, origin, enabled);
    optimizer.scores.observation = Some(Default::default());
    let active = || None;
    let cancellation = Cancellation::Signal(&active);
    let mut rng = GoRand::new(input.seed);
    let mut passes = Vec::with_capacity(input.plan.len());
    for item in &input.plan {
        let (status, changed, work, transaction_work) =
            observed_pass(&mut optimizer, &mut arena, &mut rng, item, cancellation)?;
        let points = arena
            .view(view)
            .nodes
            .iter()
            .map(|&slot| {
                let point = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
                Ok([point.x, point.y].map(|value| format!("{:016x}", value.to_bits())))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        passes.push(PassOutcome {
            status,
            changed,
            work,
            transaction_work,
            points,
            next_random: rng.int63().to_string(),
        });
        if let Some(external) = &item.external {
            if matches!(external.mode, ExternalMode::Compare) {
                optimizer.begin_external_changes(&arena);
            }
            if let Some((node, x, y)) = external.moved {
                let state = &mut arena.node_state[slots[&node]];
                state.top_left = Some(Point { x, y });
                state.position_identity = state.position_identity.wrapping_add(1);
            }
            match external.mode {
                ExternalMode::Compare => optimizer.end_external_changes(&arena),
                ExternalMode::Invalidate => optimizer.invalidate(),
            }
        }
    }
    let activity = optimizer.scores.observation.unwrap_or_default();
    Ok(Matrix {
        passes,
        memo_activity: [activity.lookups, activity.hits, activity.lower_bounds],
    })
}

pub(super) fn load_source_fixture(
    graph: &str,
    nodes: &[SourceNode],
) -> Result<(GraphArena, HashMap<i64, usize>), Error> {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(
        graph.as_bytes(),
        Some(&mut arena),
        Some(Cancellation::None),
    )
    .map_err(|_| Error::InvalidGraph)?;
    let view = arena.root();
    let slots: HashMap<i64, usize> = arena
        .view(view)
        .nodes
        .iter()
        .map(|&slot| (arena.ordered_graph.nodes[slot].id, slot))
        .collect();
    for node in nodes {
        let state = &mut arena.node_state[slots[&node.node]];
        state.margin = node.margin;
        state.loop_offsets = node
            .loop_offsets
            .map(|offsets| [7, 4, 5, 6].map(|direction| offsets[direction].unwrap_or_default()));
        state.raw_loop_offsets = node.loop_offsets.map(std::boxed::Box::new);
        if let Some((side, value)) = node.herd {
            let orientation = match side {
                4 => HerdSide::Top,
                5 => HerdSide::Right,
                6 => HerdSide::Bottom,
                7 => HerdSide::Left,
                _ => return Err(Error::InvalidGraph),
            };
            state.herd = Some(HerdId(arena.herd_records.len()));
            arena.herd_records.push(HerdAssignment {
                orientation: HerdOrientation::Side(orientation),
                value,
                ..Default::default()
            });
        }
    }
    Ok((arena, slots))
}

fn observed_pass(
    optimizer: &mut SourceSizedOptimizer,
    arena: &mut GraphArena,
    rng: &mut GoRand,
    item: &Pass,
    cancellation: Cancellation<'_>,
) -> Result<(&'static str, bool, u64, i64), Error> {
    let mut transactions = WorkGuard::new(cancellation, "LocalOptimizeTransactions", 1_000_000_000)
        .map_err(crate::limits::WorkError::into_layout_error)?;
    let mut work = OptimizationWorkGuard::new(cancellation, "LocalOptimize", item.limit)
        .map_err(crate::limits::OptimizationError::into_layout_error)?;
    let options = SizedPassOptions {
        cache_checked_positions: true,
        temperature: item.temperature,
        cancellation,
        abductions: None,
        obstacles: &[],
    };
    let res = optimizer.optimize_transaction(arena, options, rng, &mut transactions, &mut work);
    let (status, changed) = match res {
        Ok(changed) => ("ok", changed),
        Err(error) => (
            match error.into_layout_error() {
                Error::WorkLimit => "limit",
                _ => "error",
            },
            false,
        ),
    };
    Ok((status, changed, work.used(), transactions.used()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Fixture {
        input: SourceSizedMatrixInput,
        trial: usize,
        memo_activity: [u64; 3],
    }

    #[test]
    fn sized_optimizer_memo_and_plain_calls_agree_across_guards_and_external_moves() {
        // These two stock trials exercise refusal after scoring starts,
        // retained bounds, no-op external brackets, compared moves, and an
        // explicit epoch invalidation. The live checker replays all 80.
        let fixtures: Vec<Fixture> =
            serde_json::from_str(include_str!("fixtures/memo-epochs.json")).unwrap();
        for fixture in fixtures {
            let memoized = run(&fixture.input, true).unwrap();
            let plain = run(&fixture.input, false).unwrap();
            assert!(memoized.passes.iter().any(|pass| pass.status == "limit"));
            assert_eq!(
                memoized.memo_activity, fixture.memo_activity,
                "trial {}",
                fixture.trial
            );
            assert_eq!(plain.memo_activity, [0; 3]);
            for (index, (memoized, plain)) in memoized.passes.iter().zip(&plain.passes).enumerate()
            {
                assert_eq!(
                    (
                        &memoized.status,
                        memoized.changed,
                        &memoized.points,
                        &memoized.next_random
                    ),
                    (
                        &plain.status,
                        plain.changed,
                        &plain.points,
                        &plain.next_random
                    ),
                    "trial {}, pass {index}",
                    fixture.trial,
                );
            }
        }
    }
}
