// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/hierarchy_geometry_test.go.

use super::tree_captions::LayoutReceipt;
use crate::limits::Cancellation;

fn assert_layouts(test: &str, expected: usize) {
    let snapshot = include_str!("../hierarchy-geometry.json");
    let cases: Vec<LayoutReceipt> = serde_json::from_str(snapshot).unwrap();
    let mut count = 0;
    for case in cases
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(test))
    {
        count += 1;
        let (arena, _) = case.scenario.input.bind_layout(Cancellation::None).unwrap();
        assert!(arena.view(arena.root()).is_root_hierarchy, "{}", case.name);
        case.assert_layout();
    }
    assert_eq!(count, expected, "{test}");
}

macro_rules! hierarchy_layout_test {
    ($test:ident, $go:literal, $count:literal) => {
        #[test]
        fn $test() {
            assert_layouts($go, $count);
        }
    };
}

hierarchy_layout_test!(
    horizontal_hierarchy_preserves_authored_container_dimensions,
    "TestHorizontalHierarchyKeepsContainerDimensions",
    4
);
hierarchy_layout_test!(
    hierarchy_label_expands_only_its_own_rank_gap,
    "TestHierarchyLabelSpacingUsesItsOwnRankBoundary",
    4
);
hierarchy_layout_test!(
    hierarchy_reserves_the_complete_large_label_extent,
    "TestHierarchyReservesFullExtentOfLargeEdgeLabel",
    2
);
hierarchy_layout_test!(
    reversed_hierarchy_preserves_labeled_container_interiors,
    "TestReversedHierarchyPreservesLabeledBlockInteriors",
    4
);
hierarchy_layout_test!(
    compact_hierarchy_preserves_branch_spacing_and_alignment,
    "TestCompactHierarchyBranchSpacing",
    8
);
hierarchy_layout_test!(
    single_edge_ranks_preserve_clearance,
    "TestSingleEdgeRankClearance",
    3
);
hierarchy_layout_test!(
    compact_hierarchy_keeps_bypass_lanes_separate,
    "TestCompactHierarchyPreservesCrossingFreeRoutes",
    1
);
