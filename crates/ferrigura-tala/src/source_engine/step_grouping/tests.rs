// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2layouts/d2talalayout/step_grouping_test.go.

use super::{SourceStepGroupingScenario, observe};
use serde::Deserialize;
use serde_json::{Value, to_value};

#[derive(Deserialize)]
struct GoCase {
    name: String,
    replay: SourceStepGroupingScenario,
    expected: Value,
}

fn assert_go_cases(test: &str, count: usize) {
    let cases: Vec<GoCase> = serde_json::from_str(include_str!("pinned-cases.json")).unwrap();
    let cases = cases
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(test))
        .collect::<Vec<_>>();
    assert_eq!(cases.len(), count, "{test}");
    for GoCase {
        name,
        replay,
        expected,
    } in cases
    {
        let actual = to_value(observe(replay).unwrap()).unwrap();
        for field in [
            "translated",
            "prescaled",
            "grouped",
            "completion",
            "completionError",
            "consumed",
        ] {
            assert_eq!(actual[field], expected[field], "{name} {field}");
        }
    }
}

macro_rules! go_case {
    ($rust:ident, $go:ident, $count:literal) => {
        #[test]
        fn $rust() {
            assert_go_cases(stringify!($go), $count);
        }
    };
}

go_case!(
    step_order_follows_directed_flow,
    TestStepOrderFollowsDirectedFlow,
    6
);
go_case!(
    step_grouping_preserves_authored_transitions,
    TestStepGroupingPreservesAuthoredTransitions,
    12
);
go_case!(
    fused_steps_keep_explicit_positions,
    TestFusedStepsKeepExplicitPositions,
    4
);
go_case!(
    fused_steps_respect_authored_wedge_widths,
    TestFusedStepsRespectAuthoredWedgeWidths,
    3
);
go_case!(
    fused_steps_respect_authored_heights,
    TestFusedStepsRespectAuthoredHeights,
    2
);
go_case!(step_reading_direction, TestStepReadingDirection, 4);
go_case!(
    fixed_step_captions_do_not_fuse_overlapping_text,
    TestFixedStepCaptionsDoNotFuseOverlappingText,
    2
);
go_case!(
    prescaled_steps_retain_only_their_actual_connectors,
    TestPrescaledStepsRetainOnlyTheirActualConnectors,
    2
);
go_case!(
    unpainted_step_keeps_its_connectors,
    TestUnpaintedStepKeepsItsConnectors,
    3
);
go_case!(
    blank_step_transition_label_renders,
    TestBlankStepTransitionLabelRenders,
    1
);
go_case!(
    step_fusion_checks_painted_exterior_decorations,
    TestStepFusionChecksPaintedExteriorDecorations,
    19
);
go_case!(
    step_wedge_paint_includes_gradients_and_patterns,
    TestStepWedgePaintIncludesGradientsAndPatterns,
    6
);
