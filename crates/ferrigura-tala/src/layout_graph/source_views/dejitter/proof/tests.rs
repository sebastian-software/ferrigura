// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{dejitter,dejitter_atomicity}_test.go.

use serde_json::Value;

use super::*;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SourceDejitterScenario,
    expected: Value,
}

fn witness(name: &str) -> Case {
    serde_json::from_str::<Vec<Case>>(include_str!("testdata/named.json"))
        .unwrap()
        .into_iter()
        .find(|case| case.name == name)
        .expect("named pinned Go Dejitter witness")
}

fn compare(name: &str) {
    let Case {
        input, expected, ..
    } = witness(name);
    let actual = serde_json::to_value(observe(input).unwrap()).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn source_basic_dejitter_uses_the_direct_stage() {
    let (mut arena, view) = witness("named-atomic-success").input.arena().unwrap();
    arena.edge_routes.get_mut(&0).unwrap().shrink_to_fit();
    assert_eq!(
        arena.dejitter_source_routes(view, Cancellation::None),
        Ok(true)
    );
    assert_eq!(
        arena.edge_routes[&0],
        [Point { x: 12.0, y: 3.0 }, Point { x: 20.0, y: 3.0 }]
    );
}

#[test]
fn source_dejitter_moves_the_endpoint_without_an_existing_straight_peer() {
    compare("named-other-endpoint-allowed");
}

#[test]
fn source_dejitter_preserves_jitter_when_both_endpoints_have_straight_peers() {
    compare("named-both-have-straight-peer");
}

#[test]
fn source_dejitter_moves_a_port_along_its_tangent_connection() {
    compare("named-tangent-connections");
}

#[test]
fn source_dejitter_success_uses_original_position_and_route_backings() {
    compare("named-atomic-success");
}

#[test]
fn source_dejitter_cancellation_restores_an_already_adjusted_route() {
    compare("named-atomic-after-accepted-cancel");
}

#[test]
fn source_dejitter_final_poll_restores_an_already_adjusted_route() {
    compare("named-atomic-final-cancel");
}

#[test]
fn source_dejitter_panic_restores_stage_and_resumes_the_original_payload() {
    static PANIC: u32 = 61;
    let panic_payload = &PANIC;
    let scenario = witness("named-atomic-after-accepted-panic").input;
    let (mut arena, view) = scenario.arena().unwrap();
    let baseline = backings(&arena);
    let coordinates = arena.node_state[0].top_left;
    let path = arena.edge_routes[&0].clone();
    let capacity = arena.edge_routes[&0].capacity();
    let initial_costs = arena.view(view).routing_costs();
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        if polls.get() == scenario.panic_at {
            std::panic::panic_any(panic_payload);
        }
        None
    };
    let cancellation = Cancellation::Poll(&poll);
    let mut guard = WorkGuard::new(cancellation, STAGE, scenario.limit).unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.dejitter_source_routes_with_guard(view, cancellation, &mut guard)
    }));
    let payload = result.unwrap_err().downcast::<&u32>().unwrap();
    assert!(std::ptr::eq(*payload, &PANIC));
    assert_eq!(polls.get(), scenario.panic_at);
    assert_eq!(guard.used(), 52);
    assert_eq!(arena.node_state[0].top_left, coordinates);
    assert_eq!(arena.edge_routes[&0], path);
    assert_eq!(arena.edge_routes[&0].capacity(), capacity);
    assert_eq!(arena.view(view).routing_costs(), initial_costs);
    assert_eq!(
        arena.view(view).edge_length_cache.contents(),
        [(MEMO_KEY, 11.0)].into_iter().collect()
    );
    assert_eq!(backings(&arena), baseline);
}
