// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{fan_ports,post_route_atomicity,swap_ports}_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::layout_graph::source_views::route_stage::proof::{
    SourceRouteStageScenario, source_swap_checkpoints,
};
use crate::limits::CancelReason;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SourceRouteStageScenario,
    expected: Value,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("testdata/named.json")).unwrap()
}

fn case(name: &str) -> Case {
    cases().into_iter().find(|case| case.name == name).unwrap()
}

fn compare(case: Case) {
    let got = source_swap_checkpoints(vec![case.input]).unwrap();
    assert_eq!(
        serde_json::to_value(got).unwrap()[0],
        case.expected,
        "{}",
        case.name
    );
}

#[test]
fn source_swap_edge_ports() {
    compare(case("named-swap-edge-ports"));
    let (mut arena, _) = case("named-swap-edge-ports").input.arena().unwrap();
    let originals = [0, 1].map(|slot| arena.edge_routes[&slot].as_ptr());
    assert!(
        arena
            .swap_source_edge_ports_at(2, Cancellation::None)
            .unwrap()
    );
    let points = |slot: usize| {
        arena.edge_routes[&slot]
            .iter()
            .map(|point| [point.x, point.y])
            .collect::<Vec<_>>()
    };
    assert_eq!(points(0), [[113., 175.], [113., 25.], [200., 25.]]);
    assert_eq!(
        points(1),
        [[225., 50.], [225., 75.], [138., 75.], [138., 175.]]
    );
    assert_eq!(
        [0, 1].map(|slot| arena.edge_routes[&slot].as_ptr()),
        originals
    );
}

#[test]
fn source_invalid_swap_node_overlap() {
    compare(case("named-invalid-swap-node-overlap"));
    let (mut arena, _) = case("named-invalid-swap-node-overlap")
        .input
        .arena()
        .unwrap();
    let before = [0, 1, 2].map(|slot| arena.edge_routes[&slot].clone());
    assert!(
        !arena
            .swap_source_edge_ports_at(2, Cancellation::None)
            .unwrap()
    );
    assert_eq!(
        [0, 1, 2].map(|slot| &arena.edge_routes[&slot]),
        before.each_ref()
    );
}

#[test]
fn source_invalid_swap_arrowhead() {
    compare(case("named-invalid-swap-arrowhead"));
    let (mut arena, _) = case("named-invalid-swap-arrowhead").input.arena().unwrap();
    let before = [0, 1, 2].map(|slot| arena.edge_routes[&slot].clone());
    assert!(
        !arena
            .swap_source_edge_ports_at(2, Cancellation::None)
            .unwrap()
    );
    assert_eq!(
        [0, 1, 2].map(|slot| &arena.edge_routes[&slot]),
        before.each_ref()
    );
}

#[test]
fn source_swap_edge_ports_does_not_report_rolled_back_swap() {
    const NAME: &str = "named-swap-edge-ports-does-not-report-rolled-back-swap";
    compare(case(NAME));
    let fixture = case(NAME);
    let (mut arena, _) = fixture.input.arena().unwrap();
    let polls = Cell::new(0_usize);
    let cancellation = || {
        polls.set(polls.get() + 1);
        (polls.get() >= fixture.input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let before = [0, 1].map(|slot| {
        let route = &arena.edge_routes[&slot];
        (route.clone(), route.capacity(), route.as_ptr())
    });
    assert!(matches!(
        arena.swap_source_edge_ports_at(2, Cancellation::Poll(&cancellation)),
        Err(Error::Cancelled)
    ));
    assert_eq!(polls.get(), fixture.input.cancel_at);
    for (slot, (points, capacity, backing)) in before.into_iter().enumerate() {
        assert_eq!(arena.edge_routes[&slot], points);
        assert_eq!(arena.edge_routes[&slot].capacity(), capacity);
        assert_eq!(arena.edge_routes[&slot].as_ptr(), backing);
    }
}

#[test]
fn source_hierarchy_fan_retains_shared_ports_and_avoids_unrelated_obstacles() {
    for case in cases()
        .into_iter()
        .filter(|case| case.name.starts_with("named-hierarchy-fan-"))
    {
        compare(case);
    }
}

#[test]
fn source_adjacent_routes_restore_copied_backing_or_straighten_in_existing_tunnels() {
    for case in cases()
        .into_iter()
        .filter(|case| case.name.contains("adjacent-tunnels-"))
    {
        compare(case);
    }
    compare(case("narrow-occupied"));
    compare(case("turn-s-to-l"));
}

#[test]
fn source_swap_keeps_direction_and_filters_typed_endpoint_decorations() {
    for name in [
        "heading-column",
        "caption-three-bytes",
        "caption-six-bytes",
        "caption-empty",
        "two-point-route",
        "empty-route",
        "one-point-route",
        "loop",
        "fractional-crossing",
    ] {
        compare(case(name));
    }
    for case in cases()
        .into_iter()
        .filter(|case| case.name.starts_with("all-four-source-sides-"))
    {
        compare(case);
    }
}

#[test]
fn source_swap_work_exhaustion_preserves_route_backings_after_mutation() {
    compare(case("single-node-work-limit-68"));
}

#[test]
fn source_swap_propagates_a_panic_after_restoring_the_in_place_routes() {
    let name = "single-node-panic-after-in-place-mutation";
    compare(case(name));
    let fixture = case(name);
    let (mut arena, _) = fixture.input.arena().unwrap();
    let before = arena.edge_routes[&0].clone();
    let backing = arena.edge_routes[&0].as_ptr();
    let polls = Cell::new(0_usize);
    let panic_payload = &"swap route mutation";
    let cancellation = || {
        polls.set(polls.get() + 1);
        if polls.get() == fixture.input.panic_at {
            std::panic::panic_any(panic_payload);
        }
        None
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.swap_source_edge_ports_at(2, Cancellation::Poll(&cancellation))
    }));
    assert!(std::ptr::eq(
        *result.unwrap_err().downcast::<&&str>().unwrap(),
        panic_payload
    ));
    assert_eq!(arena.edge_routes[&0], before);
    assert_eq!(arena.edge_routes[&0].as_ptr(), backing);
}
