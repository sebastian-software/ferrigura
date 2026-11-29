// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/pinned_hexagon_test.go.

use super::tree_captions::LayoutReceipt;

fn pinned_layouts(name: &str) -> Vec<LayoutReceipt> {
    let cases: Vec<LayoutReceipt> =
        serde_json::from_str(include_str!("../pinned-hexagons.json")).unwrap();
    cases
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(name))
        .collect()
}

#[test]
fn pinned_hexagon_preserves_the_short_painted_border_connector() {
    let cases = pinned_layouts("TestPinned3DHexagonKeepsShortVerticalConnector");
    assert_eq!(cases.len(), 4);
    for case in cases {
        let actual = case.into_matching_layout();
        let [edge] = actual.edges.as_slice() else {
            panic!("expected one connector");
        };
        let [Some(a), Some(b)] = edge.points.as_slice() else {
            panic!("expected one straight segment");
        };
        assert_eq!(a.x, b.x);
        assert_eq!(a.y.min(b.y), 152.0);
        assert_eq!(a.y.max(b.y), 153.0);
        assert!(a.x.is_finite());
        assert!(!edge.is_curve);
    }
}

#[test]
fn touching_pinned_modifiers_get_labeled_exterior_connector_lanes() {
    let cases = pinned_layouts("TestTouchingPinnedModifiersHaveAnExteriorConnector");
    assert_eq!(cases.len(), 3);
    for case in cases {
        let vertical = case.scenario.input.objects[0]
            .geometry
            .as_ref()
            .unwrap()
            .board_shape()
            == "hexagon";
        let actual = case.into_matching_layout();
        let [edge] = actual.edges.as_slice() else {
            panic!("expected one exterior connector");
        };
        let [Some(a), Some(b), Some(c), Some(d)] = edge.points.as_slice() else {
            panic!("expected a three-segment exterior connector");
        };
        assert!(edge.label_position.is_some());
        assert!(actual.edge_label_sizes[0].into_iter().all(|side| side > 0));
        assert!(
            [a, b, c, d]
                .into_iter()
                .all(|point| point.x.is_finite() && point.y.is_finite())
        );
        if vertical {
            assert_eq!(b.x, c.x);
            assert!(b.x < 180.0);
            assert_eq!(a.y, b.y);
            assert_eq!(c.y, d.y);
        } else {
            assert_eq!(b.y, c.y);
            assert!(b.y > 250.0);
            assert_eq!(a.x, b.x);
            assert_eq!(c.x, d.x);
        }
    }
}
