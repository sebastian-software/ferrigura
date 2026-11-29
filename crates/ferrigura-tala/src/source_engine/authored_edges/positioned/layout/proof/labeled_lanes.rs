// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/labeled_lane_test.go.

use serde::Deserialize;

use super::tree_captions::LayoutReceipt;
use crate::{
    Point,
    geometry::Box,
    layout_graph::{geometry::boxes_overlap, source_views::source_edge_anchor},
    limits::Cancellation,
    route_output::RoutedLabel,
};

const DEFAULT_D2_RENDERED_STROKE: f64 = 2.0;

#[derive(Deserialize)]
struct LaneCase {
    #[serde(flatten)]
    layout: LayoutReceipt,
    captions: Vec<Caption>,
}

#[derive(Deserialize)]
struct Caption {
    edge: usize,
    terminal: Option<bool>,
    #[serde(rename = "box")]
    area: [f64; 4],
}

fn cases(name: &str) -> Vec<LaneCase> {
    let all: Vec<LaneCase> = serde_json::from_str(include_str!("../labeled-lanes.json")).unwrap();
    all.into_iter()
        .filter(|case| case.layout.name.split('/').next() == Some(name))
        .collect()
}

fn coordinates(b: Box) -> [f64; 4] {
    [b.x, b.y, b.width, b.height]
}

#[test]
fn labeled_bundle_routes_clear_the_rendered_paint_and_neighboring_text() {
    let cases = cases("TestStraightBundleLabelClearance");
    assert_eq!(cases.len(), 5);
    for case in cases {
        let name = case.layout.name.clone();
        let fill = name.ends_with("down-filled");
        let (arena, _) = case
            .layout
            .scenario
            .input
            .bind_layout(Cancellation::None)
            .unwrap();
        let result = case.layout.into_matching_layout();
        assert_eq!(case.captions.len(), 3, "{name}");
        assert_eq!(result.edges.len(), 3, "{name}");
        let mut painted = Vec::new();
        let mut unpainted = Vec::new();
        let mut wires = Vec::new();
        for caption in case.captions {
            assert!(caption.terminal.is_none(), "{name}");
            let slot = arena.view(arena.root()).edges[caption.edge];
            let edge = &result.edges[caption.edge];
            assert_eq!(arena.source_edge_label_has_fill(slot), fill, "{name}");
            let [Some(a), Some(b)] = edge.points.as_slice() else {
                panic!("{name}: expected a straight connector");
            };
            wires.push(Box {
                x: a.x.min(b.x) - 1.0,
                y: a.y.min(b.y) - 1.0,
                width: (a.x - b.x).abs() + 2.0,
                height: (a.y - b.y).abs() + 2.0,
            });
            let [width, height] = result.edge_label_sizes[caption.edge].map(|side| side as f64);
            let label = RoutedLabel {
                anchor: source_edge_anchor(edge.label_position.unwrap()).unwrap(),
                percentage: edge.label_percentage.unwrap(),
                width,
                height,
            };
            let Point { x, y } = label
                .source_top_left(&[*a, *b], DEFAULT_D2_RENDERED_STROKE)
                .unwrap();
            unpainted.push(Box {
                x,
                y,
                width,
                height,
            });
            let [px, py] = arena.source_route_label_paint_padding(slot);
            let area = Box {
                x: x - px,
                y: y - py,
                width: width + 2.0 * px,
                height: height + 2.0 * py,
            };
            assert_eq!(coordinates(area), caption.area, "{name}/{}", caption.edge);
            painted.push(area);
        }
        for (from, &area) in painted.iter().enumerate() {
            for (to, (&wire, &text)) in wires.iter().zip(&unpainted).enumerate() {
                if from != to {
                    assert!(!boxes_overlap(area, wire, 0.0), "{name}");
                    assert!(!boxes_overlap(area, text, 0.0), "{name}");
                }
            }
        }
    }
}

#[test]
fn reciprocal_terminal_captions_preserve_both_directions_with_clear_boxes() {
    let cases = cases("TestReciprocalEndpointLabelClearance");
    assert_eq!(cases.len(), 2);
    for case in cases {
        let (arena, _) = case
            .layout
            .scenario
            .input
            .bind_layout(Cancellation::None)
            .unwrap();
        let result = case.layout.into_matching_layout();
        assert_eq!(case.captions.len(), 2);
        let mut areas = Vec::new();
        for caption in case.captions {
            let slot = arena.view(arena.root()).edges[caption.edge];
            let edge = &result.edges[caption.edge];
            let [Some(a), Some(b)] = edge.points.as_slice() else {
                panic!("expected a straight reciprocal connector");
            };
            let mut route = [*a, *b];
            let mut end = usize::from(caption.terminal.unwrap());
            if arena.ordered_graph.edges[slot].reversed_for_layout {
                route.reverse();
                end = 1 - end;
            }
            let area = arena
                .source_position_route_caption(slot, end, &route)
                .unwrap()
                .unwrap()
                .area;
            assert_eq!(coordinates(area), caption.area);
            areas.push(area);
        }
        assert!(!boxes_overlap(areas[0], areas[1], 0.0));
    }
}
