// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/reversed_arrowhead_layout_test.go.

use serde::Deserialize;

use super::tree_captions::LayoutReceipt;
use crate::{
    Point,
    geometry::Box,
    layout_graph::geometry::{boxes_overlap, source_box_overlaps_line},
    limits::Cancellation,
};

#[derive(Deserialize)]
struct Case {
    #[serde(flatten)]
    layout: LayoutReceipt,
    captions: [Caption; 2],
}

#[derive(Deserialize)]
struct Caption {
    edge: usize,
    terminal: bool,
    #[serde(rename = "box")]
    area: [f64; 4],
}

#[test]
fn reciprocal_arrowhead_declarations_keep_their_authored_side_and_clear_geometry() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("../reciprocal-ends.json")).unwrap();
    assert_eq!(cases.len(), 20);
    for case in cases {
        let name = case.layout.name.clone();
        let input = &case.layout.scenario.input;
        let (arena, _) = input.bind_layout(Cancellation::None).unwrap();
        let ordered_edges = &arena.view(arena.root()).edges;
        let endpoints = case.captions.each_ref().map(|caption| {
            let slot = ordered_edges[caption.edge];
            let edge = &arena.ordered_graph.edges[slot];
            let end = usize::from(caption.terminal ^ edge.reversed_for_layout);
            let node = [edge.from, edge.to][end];
            let authored = arena.ordered_graph.nodes[node].input_index;
            assert_eq!(input.graph.nodes[authored].id, "Gateway", "{name}");
            (slot, end)
        });
        let result = case.layout.into_matching_layout();
        let paths: Vec<Vec<_>> = result
            .edges
            .iter()
            .map(|edge| edge.points.iter().map(|point| point.unwrap()).collect())
            .collect();
        assert_eq!(paths.len(), 2, "{name}");
        let areas = std::array::from_fn::<_, 2, _>(|side| {
            let receipt = &case.captions[side];
            let (slot, end) = endpoints[side];
            assert_eq!(receipt.edge, side, "{name}");
            let mut path = paths[side].clone();
            if arena.ordered_graph.edges[slot].reversed_for_layout {
                path.reverse();
            }
            let caption = arena
                .source_position_route_caption(slot, end, &path)
                .unwrap()
                .unwrap();
            assert_eq!(caption.text, ["request", "reply"][side], "{name}");
            let area = caption.area;
            assert_eq!(
                [area.x, area.y, area.width, area.height],
                receipt.area,
                "{name}/{side}"
            );
            for object in &result.objects {
                let [x, y] = object.top_left.unwrap().map(f64::trunc);
                let [width, height] = object.size.unwrap().map(f64::trunc);
                assert!(
                    !boxes_overlap(
                        Box {
                            x,
                            y,
                            width,
                            height
                        },
                        area,
                        0.0
                    ),
                    "{name}/{side}"
                );
            }
            let contains = |point: Point| {
                area.x <= point.x
                    && point.x <= area.right()
                    && area.y <= point.y
                    && point.y <= area.bottom()
            };
            for pair in paths[1 - side].windows(2) {
                assert!(
                    !source_box_overlaps_line(area, pair[0], pair[1], -0.01),
                    "{name}/{side}"
                );
                assert!(!contains(pair[1]), "{name}/{side}");
            }
            area
        });
        assert!(!boxes_overlap(areas[0], areas[1], 0.0), "{name}");
    }
}
