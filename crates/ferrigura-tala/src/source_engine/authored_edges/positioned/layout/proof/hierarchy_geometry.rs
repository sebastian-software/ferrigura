// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/hierarchy_geometry_test.go.

use super::{AuthoredLayoutScenario, observe, tree_captions::LayoutReceipt};
use crate::Error;
use crate::limits::Cancellation;
use crate::source_engine::pipeline::{self, Failure, Stage};
use crate::source_engine::{
    SourceStartup, container_direct::OrientationTrial, stages_through, transaction_work,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(untagged)]
enum HierarchyCase {
    Completed(LayoutReceipt),
    Rejected(RejectedLayout),
}

#[derive(Deserialize)]
struct RejectedLayout {
    name: String,
    scenario: AuthoredLayoutScenario,
    dimensions: [f64; 2],
}

fn assert_layouts(test: &str, expected: usize) {
    let snapshot = include_str!("../hierarchy-geometry.json");
    let cases: Vec<HierarchyCase> = serde_json::from_str(snapshot).unwrap();
    let mut count = 0;
    for case in cases {
        let name = match &case {
            HierarchyCase::Completed(case) => &case.name,
            HierarchyCase::Rejected(case) => &case.name,
        };
        if name.split('/').next() != Some(test) {
            continue;
        }
        count += 1;
        match case {
            HierarchyCase::Completed(case) => {
                let input = &case.scenario.input;
                let (arena, _) = input.bind_layout(Cancellation::None).unwrap();
                assert_eq!(
                    arena.view(arena.root()).is_root_hierarchy,
                    input.root_shape.as_deref() == Some("hierarchy"),
                    "{}",
                    case.name
                );
                case.assert_layout();
            }
            HierarchyCase::Rejected(case) => case.assert_extent_rejection(),
        }
    }
    assert_eq!(count, expected, "{test}");
}

impl RejectedLayout {
    fn assert_extent_rejection(self) {
        let (arena, _) = self.scenario.input.bind_layout(Cancellation::None).unwrap();
        let seed = self.scenario.seeds.as_ref().unwrap()[0];
        let mut workspace = SourceStartup::new(arena, seed);
        workspace.orientation = Some(OrientationTrial::default());
        let stages = stages_through(Stage::PreprocessHierarchies).unwrap();
        let mut work = transaction_work(Cancellation::None).unwrap();
        let result = pipeline::run_stages(&mut workspace, Some(stages), &mut work, None);
        let Err(Failure::Dimensions {
            stage,
            width,
            height,
            ..
        }) = result
        else {
            panic!(
                "{}: expected hierarchy dimensions, got {result:?}",
                self.name
            );
        };
        assert_eq!(stage, Stage::PreprocessHierarchies, "{}", self.name);
        assert_eq!([width, height], self.dimensions, "{}", self.name);
        assert_eq!(
            observe(self.scenario).unwrap_err(),
            Error::WorkLimit,
            "{}",
            self.name
        );
    }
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

hierarchy_layout_test!(
    multiline_hierarchy_edge_labels_stay_separate,
    "TestHierarchySeparatesMultilineEdgeLabels",
    8
);

hierarchy_layout_test!(
    hierarchy_fan_preserves_distinct_arrivals_within_capacity,
    "TestHierarchyFanDistinctArrivalsAndCapacity",
    6
);

hierarchy_layout_test!(
    straight_lane_moves_to_free_the_receiver_port,
    "TestMoveStraightLaneToClearDuplicateReceiverPort",
    1
);

hierarchy_layout_test!(
    compact_hierarchy_preserves_shared_route_departure,
    "TestCompactHierarchyKeepsSharedRouteDeparture",
    1
);

hierarchy_layout_test!(
    near_annotations_follow_the_requested_hierarchy_rank,
    "TestHierarchyNearFollowsRequestedRank",
    24
);

hierarchy_layout_test!(
    hierarchy_scopes_preserve_directed_ranks,
    "TestHierarchyScopePreservesDirectedRanks",
    6
);

hierarchy_layout_test!(
    directed_split_join_tries_fallback_or_reports_forced_extent,
    "TestDirectedSplitJoinExtentFallback",
    6
);
