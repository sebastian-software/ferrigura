// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/layoutgraph/state_test.go.

use super::Decorations;

#[test]
fn source_label_and_icon_positions_start_unfixed_and_can_be_fixed() {
    let mut decorations = Decorations {
        label_position: Some(0),
        icon_position: Some(0),
        ..Decorations::default()
    };
    let label_before = decorations.label_fixed;
    assert!(!label_before);
    decorations.fix_label_position();
    assert!(decorations.label_fixed);
    let icon_before = decorations.icon_fixed;
    assert!(!icon_before);
    decorations.fix_icon_position();
    assert!(decorations.icon_fixed);
    assert_eq!(
        (decorations.label_position, decorations.icon_position),
        (Some(0), Some(0))
    );
    println!(
        "TALA_LAYOUTGRAPH_EDGE_STATE {}",
        serde_json::json!([
            "fixed decoration positions",
            [
                label_before,
                decorations.label_fixed,
                icon_before,
                decorations.icon_fixed
            ]
        ])
    );
}
