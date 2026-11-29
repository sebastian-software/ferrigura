// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/stage_context_atomicity_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::layout_graph::source_views::route_stage::proof::{
    SourceRouteStageScenario, source_trace_border_checkpoints,
};
use crate::limits::CancelReason;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SourceRouteStageScenario,
    expected: Value,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("testdata/trace-border.json")).unwrap()
}

fn named(name: &str) -> Case {
    cases().into_iter().find(|case| case.name == name).unwrap()
}

fn compare(case: Case) {
    let receipt = source_trace_border_checkpoints(vec![case.input]).unwrap();
    let actual = serde_json::to_value(receipt).unwrap();
    assert_eq!(actual[0], case.expected, "{}", case.name);
}

#[test]
fn source_trace_cancellation_after_mutation_restores_original_route() {
    let case = named("named-cancellation-after-shape-trace");
    let (mut arena, view) = case.input.arena().unwrap();
    let before = arena.edge_routes[&0].clone();
    let pointer = arena.edge_routes[&0].as_ptr();
    let capacity = arena.edge_routes[&0].capacity();
    let polls = Cell::new(0);
    let cancel_at = case.expected["polls"].as_u64().unwrap();
    let poll = || {
        polls.set(polls.get() + 1);
        (polls.get() == cancel_at).then_some(CancelReason::Cancelled)
    };
    let actual = arena.trace_source_edges_to_shape_border(view, Cancellation::Poll(&poll));
    assert_eq!(actual, Err(Error::Cancelled));
    assert_eq!(polls.get(), cancel_at);
    assert_eq!(arena.edge_routes[&0], before);
    assert_eq!(arena.edge_routes[&0].as_ptr(), pointer);
    assert_eq!(arena.edge_routes[&0].capacity(), capacity);
    compare(case);

    let changed = named("circle-pair-traces-both-ends");
    let (mut arena, view) = changed.input.arena().unwrap();
    let before = arena.edge_routes[&0].clone();
    arena
        .trace_source_edges_to_shape_border(view, Cancellation::None)
        .unwrap();
    assert_ne!(arena.edge_routes[&0][0], before[0]);
    assert_ne!(arena.edge_routes[&0][1], before[1]);
    compare(changed);
}

#[test]
fn source_trace_rolls_back_retried_pin_path_and_node_positions_on_panic() {
    let case = named("touching-pin-vertical-true-none-post-replacement-panic");
    let (mut arena, view) = case.input.arena().unwrap();
    let before = arena.edge_routes[&0].clone();
    let pointer = arena.edge_routes[&0].as_ptr();
    let node_positions = |arena: &GraphArena| {
        arena
            .node_state
            .iter()
            .map(|node| (node.top_left, node.position_identity))
            .collect::<Vec<_>>()
    };
    let original_positions = node_positions(&arena);
    let polls = Cell::new(0);
    let panic_at = case.expected["polls"].as_u64().unwrap();
    let poll = || {
        polls.set(polls.get() + 1);
        if polls.get() == panic_at {
            std::panic::panic_any(6781_u32);
        }
        None
    };
    let actual = catch_unwind(AssertUnwindSafe(|| {
        arena.trace_source_edges_to_shape_border(view, Cancellation::Poll(&poll))
    }));
    assert_eq!(*actual.unwrap_err().downcast::<u32>().unwrap(), 6781);
    assert_eq!(polls.get(), panic_at);
    assert_eq!(arena.edge_routes[&0], before);
    assert_eq!(arena.edge_routes[&0].as_ptr(), pointer);
    assert_eq!(node_positions(&arena), original_positions);
    compare(case);
}

#[test]
fn source_trace_matches_every_outline_and_fractional_modifiers() {
    for case in cases().into_iter().filter(|case| {
        case.name.contains("-outline-size-")
            || case.name.starts_with("fractional-modifiers-")
            || case.name.starts_with("table-modifier-")
    }) {
        compare(case);
    }
}

#[test]
fn source_trace_retries_only_unobstructed_isolated_pinned_pairs() {
    for case in cases()
        .into_iter()
        .filter(|case| case.name.starts_with("touching-pin-"))
    {
        compare(case);
    }
}

#[test]
fn source_trace_respects_stage_scheduling_and_unrouted_edges() {
    for case in cases().into_iter().filter(|case| {
        case.name.starts_with("budget-")
            || case.name.starts_with("work-stride")
            || matches!(
                case.name.as_str(),
                "empty-stage" | "absent-route-retains-capacity" | "malformed-single-point-route"
            )
    }) {
        compare(case);
    }
}
