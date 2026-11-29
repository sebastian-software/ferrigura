// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/loop_clearance_test.go.

use serde::Deserialize;

use super::tree_captions::LayoutReceipt;
use crate::{Point, layout_graph::geometry::boxes_overlap, limits::Cancellation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoopCase {
    #[serde(flatten)]
    layout: LayoutReceipt,
    terminal_labels: Option<TerminalLabels>,
}

#[derive(Deserialize)]
struct TerminalLabels {
    boxes: [[f64; 4]; 2],
    targets: [Point; 2],
}

fn cases() -> Vec<LoopCase> {
    serde_json::from_str(include_str!("../loop-clearance.json")).unwrap()
}

#[test]
fn hierarchy_loops_preserve_routes_and_labels_clear_of_adjacent_ranks() {
    let cases: Vec<_> = cases()
        .into_iter()
        .filter(|case| {
            case.layout
                .name
                .starts_with("TestHierarchyLoopsClearNeighboringRanks/")
        })
        .collect();
    assert_eq!(cases.len(), 4);
    for case in cases {
        case.layout.assert_layout();
    }
}

#[test]
fn self_loop_terminal_captions_keep_distinct_ports_and_disjoint_boxes() {
    let mut cases: Vec<_> = cases()
        .into_iter()
        .filter(|case| case.layout.name == "TestSelfLoopArrowheadLabelsUseSeparatePorts")
        .collect();
    assert_eq!(cases.len(), 1);
    let case = cases.pop().unwrap();
    let expected = case.terminal_labels.unwrap();
    let (arena, _) = case
        .layout
        .scenario
        .input
        .bind_layout(Cancellation::None)
        .unwrap();
    let result = case.layout.into_matching_layout();
    let slots = &arena.view(arena.root()).edges;
    assert_eq!(slots.len(), 2);
    assert_eq!(result.edges.len(), 2);
    let mut areas = Vec::with_capacity(2);
    for (index, (&slot, edge)) in slots.iter().zip(result.edges).enumerate() {
        let points: Vec<_> = edge.points.into_iter().map(Option::unwrap).collect();
        assert_eq!(points.last().copied(), Some(expected.targets[index]));
        let caption = arena
            .source_position_route_caption(slot, 1, &points)
            .unwrap()
            .unwrap();
        let area = caption.area;
        assert_eq!(
            [area.x, area.y, area.width, area.height],
            expected.boxes[index]
        );
        areas.push(area);
    }
    assert_ne!(expected.targets[0], expected.targets[1]);
    assert!(!boxes_overlap(areas[0], areas[1], 0.0));
}
