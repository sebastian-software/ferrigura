// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::{PlacementCandidate, PlacementTransactionOptions};
use crate::limits::{CancelReason, Cancellation, WorkGuard};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementTransactionScenario {
    graph: TreePreprocessInput,
    limit: i64,
    cancel_at: usize,
    #[serde(default)]
    ignore_container_escape: bool,
    #[serde(default)]
    affect_containers: bool,
    #[serde(default)]
    loop_offsets: Vec<(usize, [f64; 4])>,
    #[serde(default)]
    margins: Vec<(usize, [f64; 4])>,
    #[serde(default)]
    edge_padding: Vec<(usize, [f64; 2])>,
    #[serde(default)]
    trials: Vec<Trial>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Trial {
    node: usize,
    to: crate::Point,
    refresh: bool,
    revert: bool,
    #[serde(default)]
    reject: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    work: i64,
    polls: usize,
    near: Vec<[i64; 2]>,
    exact: Vec<[i64; 2]>,
    failure: Option<&'static str>,
    fixed: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    trials: Vec<TrialCapture>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrialCapture {
    outcome: &'static str,
    work: i64,
    polls: usize,
    origins: Vec<Option<crate::Point>>,
    sizes: Vec<[f64; 2]>,
}

fn failure(error: Error) -> &'static str {
    match error {
        Error::Cancelled => "cancelled",
        Error::WorkLimit => "limit",
        _ => "invalid",
    }
}

/// Runs the source no-route placement transaction with an observed request guard.
/// # Errors
/// Returns an error for unrepresentable fixture slots.
pub fn placement_transaction_checkpoint(
    input: PlacementTransactionScenario,
) -> Result<impl Serialize, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    for (node, offsets) in input.loop_offsets {
        arena
            .node_state
            .get_mut(node)
            .ok_or(Error::InvalidGraph)?
            .loop_offsets = Some(offsets);
    }
    for (node, [top, right, bottom, left]) in input.margins {
        arena
            .node_state
            .get_mut(node)
            .ok_or(Error::InvalidGraph)?
            .margin = [left, top, right, bottom];
    }
    for (edge, [width, height]) in input.edge_padding {
        let body = arena
            .ordered_graph
            .edges
            .get_mut(edge)
            .ok_or(Error::InvalidGraph)?;
        body.min_width = width;
        body.min_height = height;
    }
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut capture = Capture {
        work: 0,
        polls: 0,
        near: Vec::new(),
        exact: Vec::new(),
        failure: None,
        fixed: None,
        trials: Vec::new(),
    };
    match WorkGuard::new(cancellation, "PlacementTransactions", input.limit) {
        Ok(mut work) => {
            let options = PlacementTransactionOptions {
                ignore_container_escape: input.ignore_container_escape,
                affect_containers: input.affect_containers,
                ..PlacementTransactionOptions::default()
            };
            match arena.begin_placement_transaction(view, options, &mut work) {
                Ok(mut transaction) => {
                    let set = &transaction.existing;
                    for (left, &node) in set.nodes.iter().enumerate() {
                        for (right, &other) in set.nodes.iter().enumerate().skip(left + 1) {
                            let mut pair =
                                [node, other].map(|slot| arena.ordered_graph.nodes[slot].id);
                            pair.sort_unstable();
                            if set.near[left].contains(&right) {
                                capture.near.push(pair);
                            }
                            if set.contains(node, other, true) {
                                capture.exact.push(pair);
                            }
                        }
                    }
                    capture.near.sort_unstable();
                    capture.exact.sort_unstable();
                    capture.fixed = Some(transaction.geometry.has_fixed_top_left);
                    // Both option profiles capture the same geometry and exceptions.
                    debug_assert_eq!(
                        transaction.options.ignore_container_escape,
                        input.ignore_container_escape
                    );
                    debug_assert!(
                        transaction
                            .geometry
                            .order
                            .iter()
                            .all(|&node| transaction.geometry.body(&arena, node).is_some())
                    );
                    debug_assert_eq!(transaction.view, view);
                    for trial in input.trials {
                        if trial.node >= arena.node_state.len() {
                            return Err(Error::InvalidGraph);
                        }
                        let result =
                            transaction.commit(&mut arena, cancellation, &mut work, |arena, _| {
                                arena.move_node_to(trial.node, trial.to)?;
                                Ok(if trial.reject {
                                    PlacementCandidate::Rejected
                                } else {
                                    PlacementCandidate::Accepted
                                })
                            });
                        let outcome = match result {
                            Ok(PlacementCandidate::Accepted) if trial.refresh => transaction
                                .update_state(&mut arena, &mut work)
                                .map_or_else(failure, |_| "accepted"),
                            Ok(PlacementCandidate::Accepted) => {
                                if trial.revert {
                                    transaction.rollback(&mut arena);
                                }
                                "accepted"
                            }
                            Ok(PlacementCandidate::Rejected) => "rejected",
                            Err(error) => failure(error),
                        };
                        capture.trials.push(TrialCapture {
                            outcome,
                            work: work.used(),
                            polls: polls.get(),
                            origins: arena.node_state.iter().map(|node| node.top_left).collect(),
                            sizes: arena
                                .ordered_graph
                                .nodes
                                .iter()
                                .map(|node| [node.width, node.height])
                                .collect(),
                        });
                        if !matches!(outcome, "accepted" | "rejected") {
                            break;
                        }
                    }
                }
                Err(error) => capture.failure = Some(failure(error)),
            }
            capture.work = work.used();
        }
        Err(error) => capture.failure = Some(failure(error.into_layout_error())),
    }
    capture.polls = polls.get();
    Ok(capture)
}

#[cfg(test)]
mod tests;
