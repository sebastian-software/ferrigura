// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::layout_graph::{
    LayoutGraph,
    source_views::{EdgeLabelState, RoutingCosts, SequenceEdgeFacts},
};
use crate::source_engine::{SourceStartup, pipeline::Stage};
use crate::{Graph, Point};

fn test_arena() -> GraphArena {
    let input: Graph = serde_json::from_str(r#"{
      "nodes": [
        {"id":"A","isGroup":false,"shape":"rect","width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0},
        {"id":"B","isGroup":false,"shape":"rect","width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0}
      ],
      "edges": [
        {"id":"auto","source":"A","target":"B","sourceArrow":false,"targetArrow":true,"label":"automatic","labelWidth":30,"labelHeight":12},
        {"id":"locked","source":"A","target":"B","sourceArrow":false,"targetArrow":true,"label":"locked","labelWidth":40,"labelHeight":14}
      ]
    }"#).unwrap();
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
    arena.node_state[0].top_left = Some(Point { x: 0.0, y: 0.0 });
    arena.node_state[1].top_left = Some(Point { x: 100.0, y: 0.0 });
    for (edge, anchor, percentage, y) in [
        (0, Anchor::UnlockedTop, 0.1, 5.0),
        (1, Anchor::OutsideBottomCenter, 0.9, 6.0),
    ] {
        arena
            .edge_routes
            .insert(edge, vec![Point { x: 10.0, y }, Point { x: 100.0, y }]);
        arena.edge_labels.insert(
            edge,
            EdgeLabelState {
                anchor: Some(anchor),
                percentage,
                fixed: false,
            },
        );
        arena.ordered_graph.edges[edge].is_curve = true;
    }
    let edge = &mut arena.ordered_graph.edges[0];
    edge.min_width = 23.0;
    edge.min_height = 29.0;
    arena.sequence_edge_facts.insert(
        0,
        SequenceEdgeFacts {
            invisible: true,
            ..Default::default()
        },
    );
    let root = arena.root();
    let view = arena.view_mut(root);
    *view.routing_costs_mut() = RoutingCosts {
        crossing: 101.0,
        turn: 103.0,
        non_center_port: 107.0,
    };
    view.edge_length_cache.insert(109, 113.0);
    arena
}

#[test]
fn run_all_stages_resets_route_derived_state_before_first_stage() {
    let mut workspace = SourceStartup::new(test_arena(), 1);
    workspace.run_through(Stage::Prescale).unwrap();
    let mut arena = workspace.arena;
    assert!(arena.edge_routes.is_empty());
    for edge in 0..2 {
        assert_eq!(
            arena.edge_labels[&edge].percentage.to_bits(),
            0.0_f64.to_bits()
        );
        assert!(!arena.ordered_graph.edges[edge].is_curve);
    }
    assert_eq!(arena.edge_labels[&0].anchor, None);
    assert_eq!(
        arena.edge_labels[&1].anchor,
        Some(Anchor::OutsideBottomCenter)
    );
    let edge = &arena.ordered_graph.edges[0];
    let label = edge.label.as_ref().unwrap();
    assert_eq!(label.text, "automatic");
    assert_eq!([label.width, label.height], [30.0, 12.0]);
    assert_eq!([edge.min_width, edge.min_height], [23.0, 29.0]);
    assert!(arena.sequence_edge_facts[&0].invisible);
    let root = arena.root();
    let view = arena.view_mut(root);
    assert_eq!(view.routing_costs(), RoutingCosts::default());
    assert!(view.edge_length_cache.is_empty());
    view.edge_length_cache.insert(127, 131.0);
    assert_eq!(view.edge_length_cache.get(&127), Some(131.0));
}

#[test]
fn reset_retains_fixed_label_position_and_percentage() {
    let mut arena = test_arena();
    let root = arena.root();
    let expected = EdgeLabelState {
        fixed: true,
        ..arena.edge_labels[&0]
    };
    arena.edge_labels.insert(0, expected);
    reset(&mut arena, root);
    assert_eq!(arena.edge_labels[&0], expected);
}

#[test]
fn stage_guard_propagates_cancellation_to_label_placement() {
    use std::cell::Cell;

    use crate::Error;
    use crate::limits::{CancelReason, Cancellation};
    use crate::source_engine::{pipeline::Workspace, transaction_work};

    let cancelled = Cell::new(false);
    let poll = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut transactions = transaction_work(Cancellation::Poll(&poll)).unwrap();
    let mut workspace = SourceStartup::new(test_arena(), 1);
    let routes = workspace.arena.edge_routes.clone();
    let labels = workspace.arena.edge_labels.clone();
    cancelled.set(true);
    assert_eq!(
        workspace.run_stage(Stage::PlaceLabels, &mut transactions),
        Err(Error::Cancelled)
    );
    assert_eq!(workspace.arena.edge_routes, routes);
    assert_eq!(workspace.arena.edge_labels, labels);
}
