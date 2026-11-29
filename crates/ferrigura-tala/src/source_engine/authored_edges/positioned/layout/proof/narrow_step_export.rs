// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/step_grouping_test.go.

use super::*;
use crate::{
    Point,
    layout_graph::{LayoutGraph, source_views::GraphArena},
    ovg_seed::D2ShapeKind,
};

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Anchors {
    label_position: Option<i8>,
    icon_position: Option<i8>,
    label_size: [i64; 2],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    name: String,
    scenario: AuthoredLayoutScenario,
    boxes: Vec<[f64; 4]>,
    node_labels: Vec<Anchors>,
    image_box: [f64; 4],
}

#[test]
fn narrow_step_publishes_fused_boxes_and_a_nonnegative_inside_icon() {
    let case: Receipt = serde_json::from_str(include_str!("../narrow-step-export.json")).unwrap();
    assert_eq!(case.name, "TestNarrowStepWithInteriorIconRenders");
    let raw = LayoutGraph::translate(&case.scenario.input.graph).unwrap();
    let mut arena = GraphArena::from_layout_graph(raw);
    let layout = observe(case.scenario).unwrap();
    assert_eq!(layout.objects.len(), 2);
    assert!(layout.edge_order.is_none());
    assert_eq!(layout.preserved_objects, [true, true]);
    assert_eq!(layout.preserved_edges, [false]);
    for (node, (expected_box, anchors)) in layout
        .objects
        .iter()
        .zip(case.boxes.into_iter().zip(case.node_labels))
    {
        let [x, y] = node.top_left.unwrap();
        let [w, h] = node.size.unwrap();
        assert_eq!([x, y, w, h], expected_box);
        assert_eq!(
            Anchors {
                label_position: node.label_position,
                icon_position: node.icon_position,
                label_size: node.label_size,
            },
            anchors
        );
        if let Some(icon) = node.icon_position {
            let slot = arena
                .ordered_graph
                .nodes
                .iter()
                .position(|item| item.input_index == 0)
                .unwrap();
            arena.ordered_graph.nodes[slot].width = w;
            arena.ordered_graph.nodes[slot].height = h;
            arena.node_state[slot].top_left = Some(Point { x, y });
            arena.node_state[slot].source_shape = Some(D2ShapeKind::Step);
            let rect = arena.source_label_host(slot).unwrap().icon_box(icon);
            assert_eq!([rect.x, rect.y, rect.width, rect.height], case.image_box);
            assert!(rect.width >= 0.0 && rect.height >= 0.0);
        }
    }
    assert!(layout.objects[0].icon_position.is_some());
    assert!(layout.objects[1].icon_position.is_none());
}
