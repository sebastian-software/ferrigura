// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use super::*;

#[derive(Deserialize)]
struct GoCase {
    name: String,
    input: SourceObjectAdapterScenario,
    expected: ObjectAdapterResult,
}

fn assert_go_cases(test: &str, count: usize) {
    let cases: Vec<GoCase> = serde_json::from_str(include_str!("pinned-cases.json")).unwrap();
    let cases: Vec<_> = cases
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(test))
        .collect();
    assert_eq!(cases.len(), count, "{test}");
    for case in cases {
        assert_eq!(observe(case.input).unwrap(), case.expected, "{}", case.name);
    }
}

#[test]
fn authored_object_lookup_precedes_a_near_constant() {
    assert_go_cases("TestTranslateGraphUsesObjectBeforeNearConstant", 1);
    assert_go_cases("near", 4);
}

#[test]
fn authored_object_lookup_precedes_reserved_near_parts() {
    assert_go_cases("TestTranslateGraphUsesObjectBeforeReservedNearPart", 1);
}

#[test]
fn authored_integer_attributes_reject_invalid_integers_and_out_of_range_dimensions() {
    assert_go_cases("TestTranslateGraphRejectsInvalidIntegerAttributes", 3);
}

#[test]
fn authored_locked_position_requires_both_coordinates() {
    assert_go_cases(
        "TestTranslateGraphRejectsIndependentTopAndLeftConstraints",
        2,
    );
}

#[test]
fn source_layout_preserves_a_fixed_singleton_position() {
    assert_go_cases("TestLayoutPreservesFixedSingletonPosition", 1);
}

#[test]
fn authored_geometry_rejects_invalid_source_shapes_and_styles() {
    assert_go_cases("TestTranslateGraphRejectsInvalidObjectGeometry", 8);
    assert_go_cases("geometry", 2);
}

#[test]
fn authored_sql_payload_validates_aggregate_columns_and_loads_positioned_shapes() {
    assert_go_cases("table", 4);
}
