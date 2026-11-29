// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/result_test.go.

use serde::Deserialize;
use serde_json::Value;

use super::proof::{SourceCompletedResultScenario, source_completed_result_checkpoints};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    input: SourceCompletedResultScenario,
    expected: Value,
    #[serde(default)]
    polls_allowed: Vec<u64>,
}

fn observe(name: impl Fn(&str) -> bool) {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("testdata/completed-result.json")).unwrap();
    let mut matched = 0;
    for case in cases.into_iter().filter(|case| name(&case.name)) {
        matched += 1;
        let observed = source_completed_result_checkpoints(vec![case.input]).unwrap();
        let mut actual = serde_json::to_value(observed).unwrap();
        let observed = &mut actual[0];
        if !case.polls_allowed.is_empty() {
            assert!(
                case.polls_allowed
                    .contains(&observed["polls"].as_u64().unwrap())
            );
            // The source checks hash map entries in either order.
            observed["polls"] = case.expected["polls"].clone();
        }
        assert_eq!(*observed, case.expected, "{}", case.name);
    }
    assert_ne!(matched, 0);
}

#[test]
fn source_evaluates_completed_geometry_before_scoring() {
    observe(|name| {
        matches!(
            name,
            "width-zero"
                | "missing-position"
                | "label-fraction"
                | "foreign-endpoint"
                | "duplicate-node"
        ) || name.starts_with("route-")
            || name == "node-nan"
    });
}

#[test]
fn source_evaluation_precedence_and_polls_follow_go() {
    observe(|name| {
        name == "cancellation-precedes-incomplete-route" || name.starts_with("cancel-at")
    });
}

#[test]
fn source_evaluation_checks_topology_after_geometry() {
    observe(|name| {
        matches!(
            name,
            "changed-endpoint" | "changed-node-id" | "changed-edge-id" | "unknown-omission"
        )
    });
}

#[test]
fn source_evaluation_keeps_immutable_geometry_and_style_metadata() {
    observe(|name| {
        name.starts_with("changed-") || name == "fixed-metadata-unmodified-body-allowed"
    });
}

#[test]
fn source_evaluation_accepts_layout_owned_label_and_icon_positions() {
    observe(|name| name.starts_with("nested-route-caption"));
}

#[test]
fn source_evaluation_consumes_only_transitions_of_existing_exact_sequences() {
    observe(|name| name.starts_with("sequence-"));
}

#[test]
fn source_evaluation_caps_derived_work_for_7100_edges() {
    observe(|name| {
        name == "derived-work-rejects-7100-edges" || name.starts_with("evaluation-budget-")
    });
}
