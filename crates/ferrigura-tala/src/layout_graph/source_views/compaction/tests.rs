// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Deserialize;

use super::{CompactionAxis, TransitionCompactionScenario, transition_compaction_checkpoint};
use crate::Point;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::{CancelReason, Cancellation};

#[derive(Deserialize)]
struct Fixture {
    name: String,
    input: serde_json::Value,
    expected: Expected,
}

#[derive(Deserialize, serde::Serialize)]
struct Expected {
    positions: Vec<Option<Point>>,
    visibility: Vec<[i64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidates: Option<Vec<Point>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shifted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    costs: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled: Option<Vec<bool>>,
    polls: usize,
    failure: Option<String>,
}

impl Expected {
    fn json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap()
    }
}

fn fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("testdata/transitions.json")).unwrap()
}

fn named(name: &str) -> Fixture {
    fixtures()
        .into_iter()
        .find(|case| case.name == name)
        .unwrap()
}

fn run(case: &Fixture) -> serde_json::Value {
    let input = serde_json::from_value::<TransitionCompactionScenario>(case.input.clone()).unwrap();
    serde_json::to_value(transition_compaction_checkpoint(input).unwrap()).unwrap()
}

#[test]
fn transition_matches_pinned_go_for_both_axes_and_every_rollback_poll() {
    for case in fixtures() {
        assert_eq!(run(&case), case.expected.json(), "{}", case.name);
    }
}

#[test]
fn visibility_retains_an_edge_between_overlapping_bodies() {
    let case = named("visibility-overlap");
    let actual = run(&case);
    assert_eq!(actual["visibility"], serde_json::json!([[1, 2]]));
    assert_eq!(actual, case.expected.json());
}

#[test]
fn visibility_initialization_retains_each_unblocked_pair() {
    let case = named("visibility-initialization");
    let actual = run(&case);
    assert_eq!(
        actual["visibility"],
        serde_json::json!([[1, 2], [1, 3], [1, 4], [2, 3], [3, 4]])
    );
    assert_eq!(actual, case.expected.json());
}

#[test]
fn visibility_cancels_during_a_blocker_walk() {
    let case = named("visibility-mid-blocker-scan-cancellation");
    let actual = run(&case);
    assert_eq!(actual["failure"], "cancelled");
    assert_eq!(actual["polls"], 2);
    assert_eq!(actual["visibility"], serde_json::json!([]));
    assert_eq!(actual, case.expected.json());
}

#[test]
fn cancellation_after_inflation_restores_the_translated_subtree() {
    let baseline = named("source-moves-parent-and-hidden-child");
    let cancelled = named("post-inflation-cancellation-restores-subtree");
    let moved = run(&baseline);
    let reverted = run(&cancelled);
    assert_eq!(moved["positions"][1]["x"], 10.0);
    assert_eq!(moved["positions"][2]["x"], 11.0);
    assert_eq!(reverted["failure"], "cancelled");
    assert_eq!(reverted["positions"][1]["x"], 1.0);
    assert_eq!(reverted["positions"][2]["x"], 2.0);
    assert_eq!(moved["polls"], reverted["polls"]);
    assert_eq!(reverted, cancelled.expected.json());
}

#[test]
fn a_panic_after_inflation_restores_the_translated_subtree() {
    let case = named("source-moves-parent-and-hidden-child");
    let graph: TreePreprocessInput = serde_json::from_value(case.input["graph"].clone()).unwrap();
    let mut arena = source_fixture(&graph).unwrap();
    let view = arena.root();
    arena.view_mut(view).cell_size = 1.0;
    let expected_poll = case.expected.polls;
    let before: Vec<_> = arena.node_state.iter().map(|node| node.top_left).collect();
    let costs = arena.view(view).routing_costs();
    let polls = Cell::new(0);
    let reason = || -> Option<CancelReason> {
        polls.set(polls.get() + 1);
        assert_ne!(polls.get(), expected_poll, "post-inflation panic");
        None
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.compact_source_transition(
            view,
            CompactionAxis::Horizontal,
            false,
            10.0,
            Cancellation::Poll(&reason),
        )
    }));
    assert!(result.is_err());
    assert_eq!(polls.get(), expected_poll);
    assert_eq!(
        arena
            .node_state
            .iter()
            .map(|node| node.top_left)
            .collect::<Vec<_>>(),
        before
    );
    assert_eq!(arena.view(view).routing_costs(), costs);
}

#[test]
fn candidate_generation_checks_cancellation_and_bounds() {
    let cancelled = named("candidate-range-cancels-mid-enumeration");
    let observed = run(&cancelled);
    assert_eq!(observed["failure"], "cancelled");
    assert_eq!(observed["polls"], 2);
    assert_eq!(observed["candidates"], serde_json::json!([]));
    assert_eq!(observed, cancelled.expected.json());

    let over_cap = named("candidate-range-checks-cap-before-move-allocation");
    let observed = run(&over_cap);
    assert_eq!(observed["failure"], "limit");
    assert_eq!(observed["polls"], 1);
    assert_eq!(observed["candidates"], serde_json::json!([]));
    assert_eq!(observed, over_cap.expected.json());
}

#[test]
fn nearest_end_ties_keep_the_first_visible_anchor() {
    let first = run(&named("candidate-nearest-end-tie-0-first"));
    let second = run(&named("candidate-nearest-end-tie-1-first"));
    assert_eq!(first["candidates"][0]["x"], 120.0);
    assert_eq!(second["candidates"][0]["x"], 50.0);
}

#[test]
fn visibility_shift_moves_the_root_and_its_immediate_node_only() {
    let case = named("source-visibility-components-shift");
    let actual = run(&case);
    assert_eq!(actual["shifted"], true);
    assert_eq!(actual["positions"][2]["x"], 4.0);
    assert_eq!(actual["positions"][0]["x"], 6.0);
    assert_eq!(actual["positions"][4]["x"], 20.0);
    assert_eq!(actual, case.expected.json());
}

#[test]
fn padded_group_shift_retains_owning_fixed_origin_and_moves_live_descendants() {
    let fixed = named("sized-shift-retains-fixed-origin");
    let kept = run(&fixed);
    assert_eq!(kept["shifted"], false);
    assert_eq!(kept["positions"][2]["x"], 240.0);
    assert_eq!(kept, fixed.expected.json());

    let hidden = named("shift-translates-hidden-descendant");
    let moved = run(&hidden);
    assert_eq!(moved["shifted"], true);
    assert_eq!(moved["positions"][2]["x"], 20.0);
    assert_eq!(
        moved["positions"][5],
        serde_json::json!({"x":20.25,"y":120.5})
    );
    assert_eq!(moved, hidden.expected.json());
}

#[test]
fn cancelled_group_scoring_reverts_a_speculative_translation() {
    let case = named("shift-probe-cancellation-38");
    let scores = case.input["shift"]["scores"].as_array().unwrap();
    let aborted = scores.last().unwrap();
    assert_eq!(aborted["failure"], true);
    assert_eq!(aborted["positions"][1][0].as_f64(), Some(-2.0));
    let actual = run(&case);
    assert_eq!(actual["failure"], "cancelled");
    assert_eq!(actual["positions"][1]["x"], 0.0);
    assert_eq!(actual, case.expected.json());
}

#[test]
fn regular_compaction_restores_settled_geometry_at_the_exact_work_boundary() {
    let exact = named("regular-sweep-exact-work-limit");
    let limited = named("regular-sweep-restores-at-work-minus-one");
    assert_eq!(exact.input["shift"]["moveWorkLimit"], 954);
    assert_eq!(limited.input["shift"]["moveWorkLimit"], 953);

    let accepted = run(&exact);
    let reverted = run(&limited);
    assert_eq!(accepted["positions"][1]["x"], 105.0);
    assert_eq!(reverted["positions"][1]["x"], 10.0);
    assert_ne!(accepted["costs"][1], 0.0);
    assert_eq!(reverted["costs"][1], 0.0);
    assert_eq!(reverted["failure"], "limit");
    assert_eq!(accepted, exact.expected.json());
    assert_eq!(reverted, limited.expected.json());
}

#[test]
fn cancellation_at_the_final_regular_compaction_poll_restores_the_axis() {
    let case = named("regular-sweep-cancellation-695");
    let actual = run(&case);
    assert_eq!(actual["polls"], 695);
    assert_eq!(actual["failure"], "cancelled");
    assert_eq!(actual["positions"][2]["x"], 200.0);
    assert_eq!(actual["positions"][3]["x"], 400.0);
    assert_eq!(actual["costs"][1], 0.0);
    assert_eq!(actual, case.expected.json());
}

#[test]
fn compaction_schedule_uses_four_source_keys_and_exact_hidden_state() {
    let case = named("regular-compaction-schedule-exact-state-and-four-keys");
    let actual = run(&case);
    assert_eq!(actual, case.expected.json());
    let skipped = actual["scheduled"].as_array().unwrap();
    assert_eq!(skipped.len(), 23);
    assert_eq!(skipped[0], false);
    assert_eq!(skipped[1], true);
    assert_eq!(skipped[9], false, "first key was evicted");
    assert_eq!(
        skipped[13], true,
        "non-center cost is outside the state image"
    );
    assert_eq!(
        skipped[17], false,
        "signed zero on the hidden child invalidates the image"
    );
}

#[test]
fn known_unchanged_compaction_checks_cancellation_at_the_skipped_boundary() {
    let case = named("regular-compaction-schedule-known-noop");
    let actual = run(&case);
    let cancelled = named("regular-compaction-schedule-cancels-at-skipped-pass");
    let failure = run(&cancelled);
    assert_eq!(actual["scheduled"], serde_json::json!([false, true]));
    assert_eq!(failure["scheduled"], serde_json::json!([false]));
    assert_eq!(actual["polls"], failure["polls"]);
    assert_eq!(failure["failure"], "cancelled");
    assert_eq!(failure, cancelled.expected.json());
}

#[test]
fn visibility_shift_keeps_source_equal_cost_geometry() {
    let case = named("source-shift-does-not-move-without-an-improvement");
    let actual = run(&case);
    assert_eq!(actual["shifted"], false);
    assert_eq!(actual, case.expected.json());
}

#[test]
fn compaction_rejects_invalid_factors_before_inspecting_the_graph() {
    use crate::layout_graph::source_views::tests::arena;
    use crate::limits::Cancellation;

    let mut graph = arena(1, &[]);
    let root = graph.root();
    let before = graph.node_state[0].top_left;
    let never_inspect = || panic!("an invalid factor must fail before the first graph poll");
    for factor in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            graph.compact_source_transition(
                root,
                CompactionAxis::Horizontal,
                true,
                factor,
                Cancellation::Poll(&never_inspect)
            ),
            Err(crate::Error::InvalidGraph)
        );
        assert_eq!(graph.node_state[0].top_left, before);
    }
}
