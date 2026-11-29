// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::source_engine::container_direct::directed_endpoints;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: QuarterTurnScenario,
    expected: Capture,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("../testdata/orientations.json")).unwrap()
}

#[test]
fn quarter_turn_application_and_rollback_match_go_at_compaction_boundaries() {
    for case in cases() {
        let actual = quarter_turn_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(case.expected).unwrap(),
            "{}",
            case.name
        );
    }
}

#[test]
fn container_orientation_follows_surrounding_flow() {
    for case in cases()
        .into_iter()
        .filter(|case| case.name.starts_with("vertical-quarter-turn"))
    {
        let scope = source_fixture(&case.input.graph).unwrap();
        let root = case.input.root.unwrap();
        let direction = case
            .input
            .directions
            .iter()
            .find(|(owner, _)| owner.is_none())
            .unwrap()
            .1;
        let edges = case.input.local_edges.clone();
        assert!(
            case.input
                .transitions
                .iter()
                .all(|axis| axis.before == axis.after)
        );
        let actual = serde_json::to_value(quarter_turn_checkpoint(case.input).unwrap()).unwrap();
        assert_eq!(actual["turned"], true);
        let center_y = |slot: usize| {
            let y = actual["origins"][slot]["y"].as_f64().unwrap();
            let height = actual["sizes"][slot][1].as_f64().unwrap();
            y + height / 2.0
        };
        for edge in edges {
            let [from, to] = directed_endpoints(&scope.ordered_graph.edges[edge]).unwrap();
            if direction == Direction::Bottom {
                assert!(center_y(to) > center_y(from));
            } else {
                assert!(center_y(to) < center_y(from));
            }
        }
        for &node in &scope.view(scope.root()).nodes {
            assert_eq!(actual["sizes"][node], serde_json::json!([100.0, 60.0]));
        }
        assert_eq!(actual["cell"].as_f64(), Some(100.0));
        assert_eq!(
            actual["sizes"][root],
            serde_json::json!([30_000.0, 30_000.0])
        );
    }
}

#[test]
fn container_orientation_leaves_unsupported_or_aligned_interiors_unchanged() {
    let unsupported = [
        "already-down",
        "already-up",
        "no-internal-edges",
        "surrounding-left",
        "surrounding-right",
        "local-direction",
        "fixed",
        "loop-envelope",
        "boundary-near",
        "ancestor-obstacle",
        "parallel-boundary",
        "inbound-boundary",
    ];
    for name in unsupported {
        let case = cases().into_iter().find(|case| case.name == name).unwrap();
        let source = source_fixture(&case.input.graph).unwrap();
        assert!(case.input.transitions.is_empty());
        let actual = serde_json::to_value(quarter_turn_checkpoint(case.input).unwrap()).unwrap();
        assert_eq!(actual["turned"], false);
        assert_eq!(
            actual["origins"],
            serde_json::to_value(origins(&source)).unwrap()
        );
        for (slot, node) in source.ordered_graph.nodes.iter().enumerate() {
            assert_eq!(
                actual["sizes"][slot],
                serde_json::json!([node.width, node.height])
            );
        }
    }
}

#[test]
fn quarter_turn_exercises_a_real_compaction_expansion() {
    let case = cases()
        .into_iter()
        .find(|case| case.name == "upright-boxes-require-real-axis-expansion")
        .unwrap();
    assert!(
        case.input
            .transitions
            .iter()
            .any(|axis| axis.before != axis.after)
    );
    let result = quarter_turn_checkpoint(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::to_value(case.expected).unwrap()
    );
}
