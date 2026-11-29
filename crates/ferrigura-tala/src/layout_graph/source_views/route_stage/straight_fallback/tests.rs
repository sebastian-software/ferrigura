// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{routing_cancellation,straight_fallback_atomicity}_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::layout_graph::source_views::route_stage::proof::{
    SourceRouteStageScenario, source_straight_fallback_checkpoints,
};
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    input: SourceRouteStageScenario,
    expected: Value,
    expected_amd64: Option<Value>,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("testdata/named.json")).unwrap()
}

fn case(name: &str) -> Case {
    cases().into_iter().find(|case| case.name == name).unwrap()
}

fn compare(case: Case) {
    let got = source_straight_fallback_checkpoints(vec![case.input]).unwrap();
    let other_architecture = if cfg!(target_arch = "aarch64") {
        None
    } else {
        case.expected_amd64
    };
    let expected = other_architecture.unwrap_or(case.expected);
    assert_eq!(
        serde_json::to_value(got).unwrap()[0],
        expected,
        "{}",
        case.name
    );
}

fn select(prefix: &str) -> impl Iterator<Item = Case> {
    cases()
        .into_iter()
        .filter(move |case| case.name.starts_with(prefix))
}

type RouteBefore = (Vec<Point>, usize, *const Point);

fn routes(arena: &GraphArena) -> Vec<RouteBefore> {
    (0..arena.ordered_graph.edges.len())
        .map(|slot| {
            let route = &arena.edge_routes[&slot];
            (route.to_vec(), route.capacity(), route.as_ptr())
        })
        .collect()
}

fn assert_routes(arena: &GraphArena, before: &[RouteBefore]) {
    for (slot, (points, capacity, pointer)) in before.iter().enumerate() {
        let route = &arena.edge_routes[&slot];
        assert_eq!(route, points);
        assert_eq!(route.capacity(), *capacity);
        assert_eq!(route.as_ptr(), *pointer);
    }
}

#[test]
fn source_straight_fallback_commits_route_and_initialized_routing_cost() {
    let name = "named-commits-successful-replacement";
    compare(case(name));
    let (mut arena, view) = case(name).input.arena().unwrap();
    let old_pointer = arena.edge_routes[&0].as_ptr();
    assert_eq!(arena.view(view).routing_costs(), RoutingCosts::default());
    arena
        .straight_source_edges_fallback(view, Cancellation::None)
        .unwrap();
    let route = &arena.edge_routes[&0];
    assert_eq!(
        route,
        &[Point { x: 40.0, y: 20.0 }, Point { x: 200.0, y: 20.0 }]
    );
    assert_ne!(route.as_ptr(), old_pointer);
    assert_ne!(arena.view(view).routing_costs().non_center_port, 0.0);
}

#[test]
fn source_straight_fallback_cancellation_rolls_back_one_or_two_replacements() {
    for fixture in select("named-cancellation-after-") {
        compare(case(&fixture.name));
        verify_cancellation(fixture);
    }
}

#[test]
fn source_straight_fallback_cancellation_during_cost_evaluation_restores_cache() {
    let name = "named-cancellation-during-cost-initialization";
    compare(case(name));
    verify_cancellation(case(name));
}

#[test]
fn source_straight_fallback_final_cancellation_restores_cost_only_mutation() {
    let completed = case("already-straight-retains-route-with-advanced-cost-cache");
    let last_poll = completed.expected["polls"].as_u64().unwrap();
    compare(completed);
    for name in [
        "named-original-fixed-cancellation-poll",
        "named-final-poll-restores-cost-only-mutation",
    ] {
        compare(case(name));
        verify_cancellation(case(name));
    }
    assert_eq!(
        case("named-original-fixed-cancellation-poll")
            .input
            .cancel_at,
        31
    );
    assert_eq!(
        case("named-final-poll-restores-cost-only-mutation")
            .input
            .cancel_at as u64,
        last_poll,
    );
}

fn verify_cancellation(fixture: Case) {
    let (mut arena, view) = fixture.input.arena().unwrap();
    let before = routes(&arena);
    let costs = arena.view(view).routing_costs();
    let polls = Cell::new(0_usize);
    let poll = || {
        polls.set(polls.get() + 1);
        (polls.get() >= fixture.input.cancel_at).then_some(CancelReason::Cancelled)
    };
    assert!(matches!(
        arena.straight_source_edges_fallback(view, Cancellation::Poll(&poll)),
        Err(Error::Cancelled)
    ));
    assert_eq!(polls.get(), fixture.input.cancel_at);
    assert_routes(&arena, &before);
    assert_eq!(arena.view(view).routing_costs(), costs);
}

#[test]
fn source_straight_fallback_restores_every_original_backing_and_resumes_panic() {
    for fixture in select("named-panic-after-") {
        compare(case(&fixture.name));
        let (mut arena, view) = fixture.input.arena().unwrap();
        let before = routes(&arena);
        let costs = arena.view(view).routing_costs();
        let polls = Cell::new(0_usize);
        static SENTINEL: &str = "straight fallback panic probe";
        let panic_payload = &SENTINEL;
        let poll = || {
            polls.set(polls.get() + 1);
            if polls.get() == fixture.input.panic_at {
                std::panic::panic_any(panic_payload);
            }
            None
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            arena.straight_source_edges_fallback(view, Cancellation::Poll(&poll))
        }));
        assert!(std::ptr::eq(
            *result.unwrap_err().downcast::<&&str>().unwrap(),
            &SENTINEL
        ));
        assert_eq!(polls.get(), fixture.input.panic_at);
        assert_routes(&arena, &before);
        assert_eq!(arena.view(view).routing_costs(), costs);
    }
}

#[test]
fn source_route_line_ignores_non_overlapping_unrelated_edges() {
    for fixture in select("named-ignores-unrelated-nonoverlap-") {
        compare(fixture);
    }
}

#[test]
fn source_straight_fallback_handles_shape_ports_style_and_caption_costs() {
    for prefix in [
        "raw-line-port-share-",
        "raw-line-shape-",
        "reversed-endpoint-captions-",
    ] {
        for fixture in select(prefix) {
            compare(fixture);
        }
    }
    compare(case("mixed-angle-raw-cost-14"));
}

#[test]
fn source_straight_fallback_keeps_source_candidate_and_obstacle_rules() {
    for name in [
        "ranked-origin",
        "ranked-target",
        "column",
        "grouped",
        "empty",
        "overlap",
        "jitter-at-five",
        "jitter-over-five",
        "route-empty",
        "loop",
        "blocker",
        "ancestor-blocker",
        "corner-tangency",
    ] {
        compare(case(name));
    }
}

#[test]
fn source_straight_fallback_propagates_a_non_candidate_failure() {
    struct FailingWork(Cell<usize>);
    impl SourceRouteWork for FailingWork {
        fn add(&mut self, _units: u64) -> Result<(), Error> {
            self.check()
        }

        fn check(&self) -> Result<(), Error> {
            let remaining = self.0.get();
            if remaining == 0 {
                return Err(Error::UnsupportedGraph);
            }
            self.0.set(remaining - 1);
            Ok(())
        }
    }

    let mut arena = crate::layout_graph::source_views::tests::arena(2, &[[0, 1]]);
    let root = arena.root();
    arena.node_state[1].top_left = Some(Point { x: 200.0, y: 0.0 });
    for body in &mut arena.ordered_graph.nodes {
        (body.width, body.height) = (40.0, 40.0);
    }
    arena.edge_routes.insert(
        0,
        vec![Point { x: 40.0, y: 20.0 }, Point { x: 200.0, y: 20.0 }],
    );
    let before = routes(&arena);
    let mut work = FailingWork(Cell::new(1));
    work.check().unwrap();
    assert_eq!(
        arena.evaluate_straight_fallback(root, 0, &[0], &mut work),
        Err(Error::UnsupportedGraph),
    );
    assert_routes(&arena, &before);
}
