// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{edge_simplify_safety,post_route_atomicity}_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::layout_graph::source_views::route_stage::proof::{
    SourceRouteStageScenario, source_simplify_checkpoints,
};

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SourceRouteStageScenario,
    expected: Value,
}

fn named() -> Vec<Case> {
    serde_json::from_str(include_str!("testdata/named.json")).unwrap()
}

fn witness(name: &str) -> Case {
    named().into_iter().find(|case| case.name == name).unwrap()
}

fn compare(case: Case) {
    let actual = source_simplify_checkpoints(vec![case.input]).unwrap();
    let observed = serde_json::to_value(actual).unwrap();
    assert_eq!(observed[0], case.expected, "{}", case.name);
}

#[test]
fn source_simplify_checks_both_replacement_legs_and_signed_port_approaches() {
    for case in named()
        .into_iter()
        .filter(|case| case.name.starts_with("named-both-legs-"))
    {
        compare(case);
    }
}

#[test]
fn source_simplify_checks_the_obstacle_containing_the_new_bend() {
    compare(witness("named-obstacle-at-proposed-bend"));
}

#[test]
fn source_simplify_cancellation_after_the_replacement_restores_original_route() {
    compare(witness(
        "named-post-route-cancellation-restores-exact-route",
    ));
}

#[test]
fn source_simplify_exhaustion_rolls_back_after_replacement() {
    compare(witness("post-route-budget-12"));
    compare(witness("post-route-budget-35"));
}

#[test]
fn source_simplify_panic_restores_route_and_preserves_panic_payload() {
    static SENTINEL: &str = "post-route mutation probe";
    let panic_payload = &SENTINEL;
    let case = witness("named-post-route-panic-restores-exact-route");
    let (mut arena, view) = case.input.arena().unwrap();
    let route = &arena.edge_routes[&0];
    let (points, capacity, backing) = (route.clone(), route.capacity(), route.as_ptr());
    let polls = Cell::new(0_u64);
    let panic_at = case.expected["polls"].as_u64().unwrap();
    let poll = || {
        polls.set(polls.get() + 1);
        if polls.get() == panic_at {
            std::panic::panic_any(panic_payload);
        }
        None
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.simplify_source_routes(view, Cancellation::Poll(&poll))
    }));
    let payload = result.unwrap_err().downcast::<&&str>().unwrap();
    assert!(std::ptr::eq(*payload, &SENTINEL));
    assert_eq!(polls.get(), panic_at);
    let route = &arena.edge_routes[&0];
    assert_eq!(route, &points);
    assert_eq!(route.capacity(), capacity);
    assert_eq!(route.as_ptr(), backing);
}

#[test]
fn source_simplify_uses_go_capacity_after_a_successful_replacement() {
    let (mut arena, view) = witness("named-simplification-replaces-original-backing")
        .input
        .arena()
        .unwrap();
    let backing = arena.edge_routes[&0].as_ptr();
    arena
        .simplify_source_routes(view, Cancellation::None)
        .unwrap();
    assert_ne!(arena.edge_routes[&0].as_ptr(), backing);
    assert_eq!(arena.edge_routes[&0].capacity(), 3);
    assert_eq!(
        arena.edge_routes[&0],
        [
            Point { x: 0.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
        ],
    );
}
