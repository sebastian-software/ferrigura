// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2, d2talalayout/{centered_branches,large_routing,packing_caption_geometry}_test.go.

use super::tree_captions::LayoutReceipt;

fn assert_layouts(test: &str, count: usize) {
    let archived = include_str!("../decoration-geometry.json");
    let cases: Vec<LayoutReceipt> = serde_json::from_str(archived).unwrap();
    let mut checked = 0;
    for case in cases
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(test))
    {
        checked += 1;
        case.assert_layout();
    }
    assert_eq!(checked, count, "{test}");
}

macro_rules! geometry_test {
    ($test:ident, $go:literal, $count:literal) => {
        #[test]
        fn $test() {
            assert_layouts($go, $count);
        }
    };
}

geometry_test!(
    centered_workflow_branches_are_clear,
    "TestCenteredWorkflowBranches",
    12
);
geometry_test!(
    authored_ranks_and_labels_disable_centering,
    "TestCenteredBranchesKeepAuthoredRanksAndLabels",
    5
);
geometry_test!(
    thin_shapes_keep_centered_branch_ports,
    "TestCenteredBranchesPreservePortsOnThinShapes",
    4
);
geometry_test!(
    side_ports_keep_half_pixel_centers,
    "TestCenteredBranchSidePortsKeepHalfPixels",
    8
);
geometry_test!(
    compact_compounds_preserve_shared_endpoint_routes,
    "TestCompactCompoundRoutes",
    2
);
geometry_test!(
    packing_keeps_fixed_tile_captions_clear_of_icons,
    "TestPackingIncludesFixedCaptionsOnTilesWithIcons",
    1
);
geometry_test!(
    packed_frames_fit_an_automatic_caption_among_fixed_decorations,
    "TestPackedFrameFitsAutomaticCaptionAmongFixedDecorations",
    1
);
geometry_test!(
    automatic_captions_stay_in_the_frame,
    "TestAutomaticCaptionStaysInFrameWhenFixedCaptionsTouch",
    1
);
geometry_test!(
    packed_captions_clear_sibling_icons,
    "TestPackedCaptionClearsSiblingIcon",
    1
);

#[test]
fn large_containers_keep_complete_routes_inside_the_search_limit() {
    use crate::layout_graph::source_views::route_stage::route_component::observe_search_work;

    let cases: Vec<LayoutReceipt> =
        serde_json::from_str(include_str!("../decoration-geometry.json")).unwrap();
    let mut peaks = Vec::new();
    for case in cases
        .into_iter()
        .filter(|case| case.name.starts_with("TestLargeContainerRouting/"))
    {
        assert_eq!(case.scenario.seeds.as_ref().unwrap().len(), 1);
        let name = case.name.clone();
        let ((), work) = observe_search_work(|| case.assert_layout());
        let peak = work.into_iter().max().expect("completed route search work");
        assert!(0 < peak && peak < 120_000_000, "{name}: {peak}");
        peaks.push(peak);
    }
    assert_eq!(peaks.len(), 3);
    println!("Observed native route-search work for the three large-container seeds: {peaks:?}");
}
