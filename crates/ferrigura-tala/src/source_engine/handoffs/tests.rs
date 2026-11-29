// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/handoffs_test.go.

use super::*;
use crate::geometry::Box;
use crate::layout_graph::LayoutGraph;
use crate::limits::CancelReason;
use crate::source_engine::{SourceStartup, projection::SourceLayoutBindings};
use crate::{Edge, Graph, Node};

const MATCHES: [[usize; 2]; 9] = [
    [1, 7],
    [2, 8],
    [3, 9],
    [4, 10],
    [5, 11],
    [1, 8],
    [3, 7],
    [4, 9],
    [5, 10],
];

fn measured(direction: &str, reversed: bool) -> Graph {
    let nodes = [
        "Published events",
        "Order placed",
        "Stock changed",
        "Card captured",
        "Refund issued",
        "Dispute opened",
        "Subscribers",
        "Fulfillment",
        "Availability",
        "Sales ledger",
        "Reimbursements",
        "Risk review",
    ]
    .iter()
    .enumerate()
    .map(|(index, &label)| {
        let is_group = [0, 6].contains(&index);
        let parent = [0, 6][index / 6];
        let label_width = label.len() as f64 * 7.0;
        Node {
            id: index.to_string(),
            parent_id: (!is_group).then(|| parent.to_string()),
            direction: None,
            is_group,
            shape: "rectangle".into(),
            width: label_width + 32.0,
            height: 48.0,
            label: label.into(),
            label_width,
            label_height: 20.0,
        }
    })
    .collect();
    Graph {
        direction: Some(direction.into()),
        nodes,
        edges: MATCHES
            .iter()
            .enumerate()
            .map(|(i, &[mut from, mut to])| {
                if reversed {
                    std::mem::swap(&mut from, &mut to);
                }
                link(from, to, i, reversed)
            })
            .collect(),
    }
}

fn link(from: usize, to: usize, id: usize, reversed: bool) -> Edge {
    Edge {
        id: id.to_string(),
        source: from.to_string(),
        target: to.to_string(),
        source_arrow: reversed,
        target_arrow: !reversed,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}

fn arena(input: &Graph) -> GraphArena {
    GraphArena::from_layout_graph(LayoutGraph::translate(input).unwrap())
}

fn place(arena: &mut GraphArena) -> bool {
    arena
        .place_source_handoffs(arena.root(), &HashMap::new(), Cancellation::None)
        .unwrap()
}

fn box_at(arena: &GraphArena, slot: usize) -> Box {
    let node = &arena.ordered_graph.nodes[slot];
    let position = arena.node_state[slot].top_left.unwrap();
    Box {
        x: position.x,
        y: position.y,
        width: node.width,
        height: node.height,
    }
}

fn matched_ports(arena: &GraphArena, right: bool) {
    assert_eq!(arena.view(arena.root()).nodes.len(), 12);
    assert_eq!(arena.view(arena.root()).edges.len(), 9);
    for (index, &slot) in arena.view(arena.root()).edges.iter().enumerate() {
        let edge = &arena.ordered_graph.edges[slot];
        let [from, to] = [edge.from, edge.to].map(|slot| box_at(arena, slot));
        let route = &arena.edge_routes[&slot];
        assert_eq!(route.len(), 2);
        let facing = if right {
            [from.right(), to.x]
        } else {
            [from.x, to.right()]
        };
        assert_eq!([route[0].x, route[1].x], facing);
        let centers =
            route[0].y == from.y + from.height / 2.0 && route[1].y == to.y + to.height / 2.0;
        assert_eq!(centers, index < 5);
        assert_eq!(route[0].y == route[1].y, index < 5);
    }
}

#[test]
fn source_handoffs_places_matched_ports_at_center() {
    for direction in ["LR", "RL"] {
        for reversed in [false, true] {
            let authored = measured(direction, reversed);
            let translated = LayoutGraph::translate(&authored).unwrap();
            let bindings = SourceLayoutBindings::new(&authored, &translated).unwrap();
            let mut native = GraphArena::from_layout_graph(translated);
            assert!(HandoffSource::measured(&native).supports());
            assert!(place(&mut native));
            matched_ports(&native, direction == "LR");
            let projected = bindings
                .project(&native, native.root(), &HashSet::new(), Cancellation::None)
                .unwrap();
            for (slot, route) in projected.edges.iter().enumerate() {
                let canonical = &native.edge_routes[&slot];
                let order = if reversed { [1, 0] } else { [0, 1] };
                assert_eq!(route.geometry.points, order.map(|i| canonical[i]));
            }
        }
    }
}

#[test]
fn source_handoffs_rejects_unmatched_panel_sizes() {
    let mut missing = measured("LR", false);
    missing.nodes.truncate(2);
    missing.nodes[1].parent_id = None;
    missing.edges = vec![link(0, 1, 0, false), link(0, 1, 1, false)];
    assert!(!HandoffSource::measured(&arena(&missing)).supports());

    for parent in [4, 6] {
        let mut authored = measured("LR", false);
        let mut extra = measured("LR", false).nodes.pop().unwrap();
        extra.parent_id = Some(parent.to_string());
        extra.id = "12".into();
        authored.nodes.push(extra);
        assert!(!HandoffSource::measured(&arena(&authored)).supports());
    }
}

#[test]
fn source_handoffs_preserves_saved_panel_titles() {
    let input = measured("LR", false);
    let original = arena(&input);
    let mut source = HandoffSource::measured(&original);
    let mut seeded = SourceStartup::run_seed(&original, 1, None, Cancellation::None, false)
        .unwrap()
        .arena;
    let roots = seeded.containers(seeded.root())[&None].clone();
    let titles = [INSIDE_BOTTOM_CENTER, INSIDE_TOP_CENTER];
    for (slot, code) in roots.into_iter().zip(titles) {
        let id = seeded.ordered_graph.nodes[slot].id;
        source
            .nodes
            .iter_mut()
            .find(|node| node.id == id)
            .unwrap()
            .saved_caption = Some(code);
        seeded.set_decoration_positions(slot, Some(code), None);
    }
    let trial = consider_handoffs(&original, &seeded, &source, Cancellation::None)
        .unwrap()
        .expect("handoff safely shortens routes");
    let arena = &trial.arena;
    for (&slot, code) in arena.containers(arena.root())[&None].iter().zip(titles) {
        assert_eq!(arena.label_position(slot), Some(code));
        let panel = box_at(arena, slot);
        let height = arena.ordered_graph.nodes[slot]
            .label
            .as_ref()
            .unwrap()
            .height;
        let range = if code == INSIDE_BOTTOM_CENTER {
            [panel.bottom() - 5.0 - height, panel.bottom() - 5.0]
        } else {
            [panel.y + 5.0, panel.y + 5.0 + height]
        };
        for &child in &arena.containers(arena.root())[&Some(slot)] {
            let child = box_at(arena, child);
            assert!(child.y >= range[1] || child.bottom() <= range[0]);
        }
    }
    matched_ports(arena, true);
}

#[test]
fn source_handoffs_falls_back_for_constrained_or_ambiguous_connections() {
    let input = measured("LR", false);
    let original = arena(&input);
    let rejected: [fn(&mut HandoffSource); 9] = [
        |source| source.root_rectangle = false,
        |source| source.nodes[6].rectangle = false,
        |source| source.nodes[0].direction = true,
        |source| source.nodes[0].explicit_dimensions = true,
        |source| source.nodes[6].fixed_origin = true,
        |source| source.edges[0].caption = true,
        |source| source.nodes[2].explicit_caption = true,
        |source| source.nodes[0].explicit_caption = true,
        |source| source.edges[0].arrowheads = true,
    ];
    for reject in rejected {
        let mut source = HandoffSource::measured(&original);
        reject(&mut source);
        assert!(!source.supports());
    }
    for (from, to) in [(2, 7), (2, 8), (1, 2), (8, 1)] {
        let mut graph = measured("LR", false);
        graph.edges.push(link(from, to, 9, false));
        let mut native = arena(&graph);
        let before = native.ordered_graph.clone();
        assert!(!place(&mut native));
        assert_eq!(native.ordered_graph, before);
        assert!(native.edge_routes.is_empty());
    }
    let mut hidden = arena(&input);
    hidden.node_state[4].invisible = true;
    assert!(!place(&mut hidden));
}

#[test]
fn source_handoffs_ports_require_interior_rendered_pixels() {
    for direction in ["LR", "RL"] {
        for endpoint in [2, 11] {
            for height in [1.0, 2.0] {
                let mut authored = measured(direction, false);
                let body = &mut authored.nodes[endpoint];
                body.height = height;
                body.label.clear();
                body.label_width = 0.0;
                body.label_height = 0.0;
                let mut native = arena(&authored);
                assert_eq!(place(&mut native), height == 2.0);
            }
        }
    }
}

#[test]
fn source_handoffs_cancellation_during_row_order_leaves_geometry_unpublished() {
    let mut native = arena(&measured("LR", false));
    let before = native.ordered_graph.clone();
    let polls = std::cell::Cell::new(0);
    let cancellation = || {
        polls.set(polls.get() + 1);
        (polls.get() >= 10).then_some(CancelReason::Cancelled)
    };
    let view = native.root();
    assert_eq!(
        native.place_source_handoffs(view, &HashMap::new(), Cancellation::Poll(&cancellation)),
        Err(Error::Cancelled)
    );
    assert_eq!(native.ordered_graph, before);
    assert!(native.node_state.iter().all(|node| node.top_left.is_none()));
    assert!(native.edge_routes.is_empty());
}
