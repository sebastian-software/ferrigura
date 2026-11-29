// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/leaf_caption_rank_test.go.

use serde::Deserialize;

use super::tree_captions::LayoutReceipt;
use crate::{geometry::Box, layout_graph::geometry::boxes_overlap, limits::Cancellation};

#[derive(Deserialize)]
struct LeafCase {
    #[serde(flatten)]
    layout: LayoutReceipt,
    captions: Vec<CaptionReceipt>,
}

#[derive(Deserialize)]
struct CaptionReceipt {
    edge: usize,
    end: usize,
    #[serde(rename = "box")]
    area: [f64; 4],
}

fn assert_leaf_captions(name: &str, count: usize, caption_count: usize, avoid_nodes: bool) {
    let cases: Vec<LeafCase> = serde_json::from_str(include_str!("../leaf-captions.json")).unwrap();
    let cases: Vec<_> = cases
        .into_iter()
        .filter(|case| case.layout.name.split('/').next() == Some(name))
        .collect();
    assert_eq!(cases.len(), count);
    for case in cases {
        let name = case.layout.name.clone();
        assert_eq!(case.captions.len(), caption_count, "{name}");
        let (arena, _) = case
            .layout
            .scenario
            .input
            .bind_layout(Cancellation::None)
            .unwrap();
        let result = case.layout.into_matching_layout();
        let edge_slots = &arena.view(arena.root()).edges;
        let mut areas: Vec<Box> = Vec::with_capacity(caption_count);
        for caption in case.captions {
            let slot = edge_slots[caption.edge];
            let mut end = caption.end;
            let mut route: Vec<_> = result.edges[caption.edge]
                .points
                .iter()
                .map(|point| point.unwrap())
                .collect();
            if arena.ordered_graph.edges[slot].reversed_for_layout {
                route.reverse();
                end = 1 - end;
            }
            let actual = arena
                .source_position_route_caption(slot, end, &route)
                .unwrap()
                .unwrap();
            let area = actual.area;
            assert_eq!(
                [area.x, area.y, area.width, area.height],
                caption.area,
                "{name}/{}",
                caption.edge
            );
            assert!(
                areas.iter().all(|&other| !boxes_overlap(other, area, 0.0)),
                "{name}"
            );
            if avoid_nodes {
                for node in &result.objects {
                    let [x, y] = node.top_left.unwrap();
                    let [width, height] = node.size.unwrap();
                    let body = Box {
                        x: x.trunc(),
                        y: y.trunc(),
                        width: width.trunc(),
                        height: height.trunc(),
                    };
                    assert!(!boxes_overlap(body, area, 0.0), "{name}");
                }
            }
            areas.push(area);
        }
    }
}

#[test]
fn terminal_annotations_on_nonadjacent_leaves_keep_disjoint_boxes() {
    assert_leaf_captions("TestTreeNonadjacentLeafAnnotations", 8, 2, false);
}

#[test]
fn horizontal_pinned_tree_captions_clear_other_captions_and_nodes() {
    assert_leaf_captions(
        "TestHorizontalPinnedTreeKeepsTerminalCaptionClearance",
        1,
        4,
        true,
    );
}
