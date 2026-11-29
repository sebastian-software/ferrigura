// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{pinned_canvas,decoration_clearance}_test.go.

use serde::Deserialize;

use super::tree_captions::LayoutReceipt;
use crate::{
    Point,
    geometry::Box,
    layout_graph::{
        AuthoredObjectState, AuthoredRouteState, geometry::boxes_overlap, source_views::GraphArena,
    },
    limits::Cancellation,
    source_engine::authored_edges::positioned,
};

const ICON: &str = "TestFixedIconUsesAvailableSpaceForAutomaticCaption";

#[derive(Deserialize)]
struct Suite {
    layouts: Vec<LayoutReceipt>,
    routes: Vec<RouteCase>,
    metrics: Vec<Measured>,
}

#[derive(Deserialize)]
struct RouteCase {
    name: String,
    scenario: positioned::AuthoredPositionedScenario,
    expected: positioned::RouteObservation,
}

#[derive(Deserialize)]
struct Measured {
    name: String,
    metric: Metric,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Metric {
    Extent {
        viewport: [f64; 4],
        caption_position: i8,
    },
    Siblings {
        boxes: [[f64; 4]; 2],
    },
}

fn suite() -> Suite {
    serde_json::from_str(include_str!("../canvas-captions.json")).unwrap()
}

fn fit_node(arena: &mut GraphArena, node: usize, state: &AuthoredObjectState) {
    let [x, y] = state.top_left.unwrap().map(f64::trunc);
    let [w, h] = state.size.unwrap().map(f64::trunc);
    arena.node_state[node].top_left = Some(Point { x, y });
    arena.ordered_graph.nodes[node].width = w;
    arena.ordered_graph.nodes[node].height = h;
}

fn observed_viewport(
    arena: &mut GraphArena,
    nodes: &[AuthoredObjectState],
    edges: &[AuthoredRouteState],
) -> [f64; 4] {
    // These fixtures use D2's default two-pixel shape and connector strokes.
    let mut extents = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut area = |left: f64, top: f64, right: f64, bottom: f64| {
        extents[0] = extents[0].min(left);
        extents[1] = extents[1].min(top);
        extents[2] = extents[2].max(right);
        extents[3] = extents[3].max(bottom);
    };
    for slot in 0..arena.ordered_graph.nodes.len() {
        let state = &nodes[arena.ordered_graph.nodes[slot].input_index];
        fit_node(arena, slot, state);
        let host = arena.source_label_host(slot).unwrap();
        let body = host.outer;
        area(
            body.x - 1.0,
            body.y - 1.0,
            body.right() + 1.0,
            body.bottom() + 1.0,
        );
        if let Some(label) = state.label_position {
            let caption = host.caption_box(label, state.label_size.map(|value| value as f64));
            area(
                caption.x.trunc(),
                caption.y.trunc(),
                caption.x.trunc() + caption.width,
                caption.y.trunc() + caption.height,
            );
        }
        if let Some(icon) = state.icon_position {
            let icon = host.icon_box(icon);
            area(
                icon.x.floor(),
                icon.y.floor(),
                icon.right().ceil(),
                icon.bottom().ceil(),
            );
        }
    }
    for edge in edges {
        assert!(edge.label_position.is_none());
        for point in edge.points.iter().flatten() {
            area(
                point.x.floor() - 1.0,
                point.y.floor() - 1.0,
                point.x.ceil() + 1.0,
                point.y.ceil() + 1.0,
            );
        }
    }
    extents
}

#[test]
fn fixed_icon_uses_available_space_and_preserves_rendered_extent() {
    let suite = suite();
    let mut observations = 0;
    let mut extents = 0;
    let metric = |name: &str| {
        suite
            .metrics
            .iter()
            .find(|record| record.name == name)
            .unwrap()
            .metric
    };
    for case in suite
        .layouts
        .into_iter()
        .filter(|case| case.name.starts_with(ICON))
    {
        observations += 1;
        let name = case.name.clone();
        let Metric::Extent {
            viewport,
            caption_position,
        } = metric(&name)
        else {
            unreachable!()
        };
        let input = &case.scenario.input;
        let slots = ["Lead", "Gate"]
            .map(|identifier| input.objects.iter().position(|node| node.id == identifier));
        let (mut arena, _) = input.bind_layout(Cancellation::None).unwrap();
        let layout = case.into_matching_layout();
        if let [Some(lead), Some(gate)] = slots {
            assert_eq!(
                layout.objects[lead].label_position,
                Some(caption_position),
                "{name}"
            );
            assert_eq!(layout.objects[gate].icon_position, Some(2), "{name}");
        }
        if !name.ends_with("/external_near_connection") {
            assert_eq!(
                observed_viewport(&mut arena, &layout.objects, &layout.edges),
                viewport,
                "{name}"
            );
            extents += 1;
        }
    }
    assert_eq!(observations, 6);
    assert_eq!(suite.routes.len(), 1);
    for case in suite.routes {
        let Metric::Extent { viewport, .. } = metric(&case.name) else {
            unreachable!()
        };
        let input = &case.scenario.input;
        let nodes: Vec<_> = (0..input.objects.len())
            .map(|slot| input.object_layout(slot).unwrap())
            .collect();
        let (mut arena, _) = input.bind_layout(Cancellation::None).unwrap();
        let routed = positioned::observe(case.scenario).unwrap();
        assert_eq!(routed, case.expected);
        assert_eq!(
            observed_viewport(&mut arena, &nodes, &routed.edges),
            viewport,
            "{}",
            case.name
        );
        extents += 1;
    }
    assert_eq!(extents, 5);
}

#[test]
fn disconnected_canvas_keeps_all_tiles_relative_to_each_authored_pin() {
    let cases: Vec<_> = suite()
        .layouts
        .into_iter()
        .filter(|case| case.name == "TestDisconnectedTilesFollowTranslatedCanvasPin")
        .collect();
    assert_eq!(cases.len(), 3);
    let mut reference = None;
    for case in cases {
        let input = &case.scenario.input;
        let slot = input
            .objects
            .iter()
            .position(|node| node.id == "gateway")
            .unwrap();
        let node = &input.objects[slot];
        let pin =
            [&node.left, &node.top].map(|value| value.as_deref().unwrap().parse::<f64>().unwrap());
        let layout = case.into_matching_layout();
        assert_eq!(layout.objects[slot].top_left, Some(pin));
        let relatives: Vec<_> = layout
            .objects
            .iter()
            .map(|object| {
                let [x, y] = object.top_left.unwrap();
                [x - pin[0], y - pin[1]]
            })
            .collect();
        assert_eq!(
            reference.get_or_insert_with(|| relatives.clone()),
            &relatives
        );
    }
}

#[test]
fn packed_canvas_siblings_preserve_clear_external_decoration() {
    let Suite {
        layouts, metrics, ..
    } = suite();
    let name = "TestCanvasPackingPreservesDecoratedSiblings";
    let mut layouts: Vec<_> = layouts
        .into_iter()
        .filter(|case| case.name == name)
        .collect();
    assert_eq!(layouts.len(), 1);
    let case = layouts.pop().unwrap();
    let Metric::Siblings { boxes } = metrics
        .into_iter()
        .find(|item| item.name == name)
        .unwrap()
        .metric
    else {
        unreachable!()
    };
    let (mut arena, _) = case.scenario.input.bind_layout(Cancellation::None).unwrap();
    let layout = case.into_matching_layout();
    let captions = ["node6", "node7"].map(|name| {
        let slot = arena
            .ordered_graph
            .nodes
            .iter()
            .position(|node| node.absolute_id == name)
            .unwrap();
        let state = &layout.objects[arena.ordered_graph.nodes[slot].input_index];
        fit_node(&mut arena, slot, state);
        arena.source_label_host(slot).unwrap().caption_box(
            state.label_position.unwrap(),
            state.label_size.map(|value| value as f64),
        )
    });
    assert_eq!(
        captions.map(
            |Box {
                 x,
                 y,
                 width,
                 height,
             }| [x, y, width, height]
        ),
        boxes
    );
    assert!(!boxes_overlap(captions[0], captions[1], 0.0));
}
