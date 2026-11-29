// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{compound_decoration,compound_packing,compound_near}_test.go.

use super::tree_captions::LayoutReceipt;
use crate::limits::Cancellation;
use crate::source_engine::authored_edges::positioned;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompoundLayout {
    object_ids: Vec<String>,
    entity_ids: Vec<i64>,
    #[serde(flatten)]
    receipt: LayoutReceipt,
}

fn assert_layouts(test: &str, count: usize) {
    assert_layouts_in(include_str!("../compound-decoration.json"), test, count);
}

fn assert_layouts_in(receipt: &str, test: &str, count: usize) {
    let cases: Vec<CompoundLayout> = serde_json::from_str(receipt).unwrap();
    let mut matched = 0;
    for case in cases
        .into_iter()
        .filter(|case| case.receipt.name.split('/').next() == Some(test))
    {
        matched += 1;
        let graph = &case.receipt.scenario.input;
        let (arena, _) = graph.bind_layout(Cancellation::None).unwrap();
        let nodes = &arena.ordered_graph.nodes;
        assert_eq!(nodes.len(), case.object_ids.len());
        let mut bound_nears = 0;
        for (note, node) in nodes.iter().enumerate() {
            let authored = &graph.graph.nodes[node.input_index];
            assert_eq!(node.absolute_id, case.object_ids[node.input_index]);
            assert_eq!(node.id, case.entity_ids[node.input_index]);
            let parent = node.parent.map(|slot| nodes[slot].absolute_id.as_str());
            assert_eq!(parent, authored.parent_id.as_deref());
            let raw = &graph.objects[node.input_index];
            for (actual, authored) in [
                (node.desired_width, raw.width.as_deref()),
                (node.desired_height, raw.height.as_deref()),
            ] {
                assert_eq!(actual, authored.map(|value| value.parse::<f64>().unwrap()));
            }
            if let Some(near) = &raw.near {
                let key = near
                    .iter()
                    .map(|part| part.as_deref().unwrap())
                    .collect::<Vec<_>>()
                    .join(".");
                let slot = nodes.iter().position(|peer| peer.absolute_id == key);
                if let Some(slot) = slot {
                    assert!(arena.node_state[note].nears.contains(&slot));
                    assert!(arena.node_state[slot].nears.contains(&note));
                    bound_nears += 1;
                }
            }
        }
        if test == "TestNearTargetsOrdinaryCompoundMember" {
            assert_eq!(bound_nears, 1);
        }
        case.receipt.assert_layout();
    }
    assert_eq!(matched, count, "{test}");
}

macro_rules! compound_layout_test {
    ($test:ident, $go:literal, $count:literal) => {
        #[test]
        fn $test() {
            assert_layouts($go, $count);
        }
    };
}

compound_layout_test!(
    fixed_exterior_captions_are_separated,
    "TestCompoundSeparatesFixedExteriorCaptions",
    1
);
compound_layout_test!(
    each_icon_size_fits_exterior_margins,
    "TestCompoundFitsAuthoredExteriorIcon",
    4
);
compound_layout_test!(
    centered_title_clears_the_child,
    "TestCompoundKeepsCenteredTitleClearOfChild",
    3
);
compound_layout_test!(
    circle_honors_authored_height,
    "TestCompoundCircleHonorsAuthoredHeight",
    1
);
compound_layout_test!(
    centered_title_uses_room_beside_other_frames,
    "TestCenteredTitleUsesRoomInsideNeighboringFrames",
    1
);
compound_layout_test!(
    square_title_uses_the_fitted_side,
    "TestCompoundSquareCentersTitleUsingItsFittedSide",
    2
);
compound_layout_test!(
    authored_frame_fits_one_plain_tile,
    "TestAuthoredFrameFitsOnePlainTile",
    3
);
compound_layout_test!(
    exterior_frame_icon_leaves_inner_margins,
    "TestExteriorFrameIconLeavesInnerMarginsAvailable",
    4
);
compound_layout_test!(
    anchored_caption_stays_inside_the_frame,
    "TestAnchoredCaptionUsesSpaceInsideTheExistingFrame",
    4
);
compound_layout_test!(
    isolated_oval_clears_title_at_existing_size,
    "TestIsolatedOvalClearsTitleWithoutGrowing",
    1
);
compound_layout_test!(
    frame_clears_centered_icon_only_with_room,
    "TestIsolatedFrameClearsCenteredIconOnlyWithRoom",
    2
);
compound_layout_test!(
    tree_image_keeps_its_own_icon_footprint,
    "TestTreeImageUsesItsBodyForIcon",
    3
);

#[derive(Deserialize)]
struct CompoundRoutes {
    name: String,
    scenario: positioned::AuthoredPositionedScenario,
    expected: positioned::RouteObservation,
}

#[test]
fn partial_layouts_preserve_tile_position_and_reroute_the_hidden_edge() {
    const NAME: &str = "TestFramePreservesTilePositionWhenNestedLayoutHidesAnEdge";
    assert_layouts(NAME, 4);

    let cases: Vec<CompoundRoutes> =
        serde_json::from_str(include_str!("../compound-routes.json")).unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        assert_eq!(case.name, NAME);
        assert_eq!(positioned::observe(case.scenario).unwrap(), case.expected);
    }
}

const PACKING: &str = include_str!("../compound-packing.json");

#[test]
fn compound_uses_available_space_on_the_requested_axis() {
    assert_layouts_in(PACKING, "TestCompoundUsesAvailableSpaceOnRequestedAxis", 2);
}

#[test]
fn compound_fits_two_requested_dimensions() {
    assert_layouts_in(PACKING, "TestCompoundFitsTwoRequestedDimensions", 2);
}

#[test]
fn compound_fits_a_fixed_exterior_caption_once() {
    assert_layouts_in(PACKING, "TestCompoundFitsFixedExteriorCaptionOnce", 1);
}

#[test]
fn compound_keeps_the_authored_caption_clear_of_its_sibling() {
    assert_layouts_in(PACKING, "TestCompoundKeepsAuthoredCaptionClearOfSibling", 1);
}

#[test]
fn near_targets_the_authored_compound_member_across_grouping_and_insertion_order() {
    assert_layouts_in(PACKING, "TestNearTargetsOrdinaryCompoundMember", 8);
}
