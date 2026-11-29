// SPDX-License-Identifier: MPL-2.0

use super::{super::tests::arena, *};
use crate::Point;
use crate::layout_graph::source_views::{ClusterView, HerdAssignment, SequenceId, SequenceView};

#[test]
fn complete_source_image_includes_hidden_geometry_cluster_policy_and_herd_fences() {
    let mut arena = arena(7, &[]);
    let view = arena.root();
    arena.view_mut(view).nodes = vec![0, 1, 2];
    // The snapshot follows every declared raw table row.
    arena.containers_mut(view).insert(Some(0), vec![3]);
    arena.clusters_mut(view).insert(1, ClusterId(0));
    arena.cluster_records.push(ClusterView {
        vessel: Some(1),
        nodes: vec![4].into(),
        arrangement: Some(Arrangement::Row),
        desired_arrangement: Some(Arrangement::Row),
        ..ClusterView::default()
    });
    arena.sequences_mut(view).insert(3, SequenceId(0));
    arena.sequence_records.push(SequenceView {
        vessel: Some(3),
        nodes: vec![5].into(),
        ..SequenceView::default()
    });
    arena.node_state[5].herd = Some(HerdId(0));
    arena.herd_records.push(HerdAssignment::default());
    arena.node_state[4].top_left = None;
    let mut image = OptimizerGraphImage::default();
    image.capture(&arena, view);
    assert_eq!(
        image.nodes.iter().map(|node| node.slot).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    assert!(image.unchanged(&arena, view));
    arena.node_state[4].top_left = Some(Point { x: 1.0, y: 0.0 });
    assert!(!image.unchanged(&arena, view));
    image.capture(&arena, view);
    arena.node_state[5].top_left.as_mut().unwrap().y = -0.0;
    assert!(!image.unchanged(&arena, view));
    image.capture(&arena, view);
    arena.cluster_records[0].desired_arrangement = Some(Arrangement::Column);
    assert!(!image.unchanged(&arena, view));
    image.capture(&arena, view);
    arena.herd_records[0].value = 40.0;
    assert!(!image.unchanged(&arena, view));
    image.capture(&arena, view);
    arena.ordered_graph.nodes[5].height = 11.0;
    assert!(!image.unchanged(&arena, view));
}

#[test]
fn source_image_requires_order_and_exact_turn_and_crossing_cost_bits() {
    let mut arena = arena(3, &[]);
    let view = arena.root();
    let mut image = OptimizerGraphImage::default();
    image.capture(&arena, view);
    arena.view_mut(view).routing_costs_mut().non_center_port = 100.0;
    assert!(image.unchanged(&arena, view));
    arena.view_mut(view).routing_costs_mut().crossing = -0.0;
    assert!(!image.unchanged(&arena, view));
    image.capture(&arena, view);
    arena.view_mut(view).routing_costs_mut().turn = 10.0;
    assert!(!image.unchanged(&arena, view));
    image.capture(&arena, view);
    arena.view_mut(view).nodes.swap(0, 1);
    assert!(!image.unchanged(&arena, view));
}
