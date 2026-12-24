// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{clone_internal,clone_parity}_test.go.

use std::cell::Cell;

use super::*;
use crate::Point;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::source_views::{RoutingCosts, tests::arena};
use crate::limits::{CancelReason, WorkErrorKind};

#[test]
fn clone_preserves_routing_costs_and_resets_derived_state() {
    let mut original = arena(1, &[]);
    let root = original.root();
    original.containers_mut(root).clear();
    let costs = RoutingCosts {
        crossing: 11.0,
        turn: 12.0,
        non_center_port: 13.0,
    };
    *original.view_mut(root).routing_costs_mut() = costs;
    original.view_mut(root).edge_length_cache.insert(99, 14.0);
    original.node_state[0].margin = [1.0, 2.0, 3.0, 4.0];
    original.node_state[0].padding = [5.0, 6.0, 7.0, 8.0];

    let mut cloned = original
        .clone_source_view(root, Some(Cancellation::None))
        .unwrap();
    assert_eq!(cloned.view(root).routing_costs(), costs);
    assert!(cloned.view(root).edge_length_cache.is_empty());
    assert_eq!(cloned.node_state[0].margin, [0.0; 4]);
    assert_eq!(cloned.node_state[0].padding, [0.0; 4]);
    cloned.view_mut(root).edge_length_cache.insert(1, 2.0);
    assert!(original.view(root).edge_length_cache.get(&1).is_none());
}

#[test]
fn clone_rejects_duplicate_zero_id_edge_record() {
    let mut original = arena(2, &[[0, 1]]);
    let root = original.root();
    original.ordered_graph.edges[0].id = 0;
    original.view_mut(root).edges.push(0);
    assert_eq!(
        original
            .clone_source_view(root, Some(Cancellation::None))
            .err(),
        Some(CloneError::DuplicateEdgeRecord(0)),
    );
}

#[test]
fn clone_rejects_cluster_and_sequence_vessel_key_mismatch() {
    for (is_sequence, name) in [(false, "cluster"), (true, "sequence")] {
        let mut original = arena(if is_sequence { 4 } else { 2 }, &[]);
        let root = original.root();
        let tables = original.view(root).entities;
        if is_sequence {
            original.sequence_records.push(SequenceView {
                vessel: Some(1),
                nodes: vec![2, 3].into(),
                ..SequenceView::default()
            });
            original.sequences_mut(root).insert(0, SequenceId(0));
        } else {
            original.cluster_records.push(ClusterView {
                vessel: Some(1),
                nodes: Default::default(),
                ..ClusterView::default()
            });
            original
                .tables
                .clusters
                .get_mut(tables.clusters)
                .insert(0, ClusterId(0));
        }
        assert_eq!(
            original
                .clone_source_view(root, Some(Cancellation::None))
                .err(),
            Some(CloneError::VesselKey(name)),
        );
    }
}

#[test]
fn clone_rejects_missing_context() {
    let original = arena(0, &[]);
    assert_eq!(
        original.clone_source_view(original.root(), None).err(),
        Some(CloneError::Work(WorkError {
            location: STAGE,
            kind: WorkErrorKind::MissingContext
        })),
    );
}

#[test]
fn clone_observes_cancellation_inside_the_bounded_copy() {
    let mut original = arena(2, &[[0, 1]]);
    let view = original.root();
    original.containers_mut(view).clear();
    let points: Vec<_> = (0..256)
        .map(|i| Point {
            x: f64::from(i),
            y: f64::from(i),
        })
        .collect();
    original.edge_routes.insert(0, points.clone());

    let calls = Cell::new(0);
    let preflight = || {
        calls.set(calls.get() + 1);
        None
    };
    original
        .validate_source_view(view, Cancellation::Poll(&preflight), "SerializeGraph")
        .unwrap();
    let preflight_calls = calls.get();
    assert_eq!(preflight_calls, 10);
    calls.set(0);
    original
        .clone_source_view(view, Some(Cancellation::Poll(&preflight)))
        .unwrap();
    assert_eq!(calls.get(), 16);
    calls.set(0);
    let cancelled_at = preflight_calls + 2;
    let cancel = || {
        calls.set(calls.get() + 1);
        (calls.get() == cancelled_at).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        original
            .clone_source_view(view, Some(Cancellation::Poll(&cancel)))
            .err(),
        Some(CloneError::Work(WorkError {
            location: STAGE,
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        })),
    );
    assert_eq!(calls.get(), cancelled_at);
    assert_eq!(original.edge_routes[&0], points);
    assert_eq!(original.view(view).edges, [0]);
}

#[test]
fn clone_rebinds_groups_and_trees_and_keeps_only_active_nodes() {
    let mut original = arena(8, &[[2, 0], [5, 0], [0, 7]]);
    let root = original.root();
    original.containers_mut(root).clear();
    original.view_mut(root).nodes = vec![0, 1, 4];
    original.view_mut(root).edges = vec![0, 1];
    original.view_mut(root).cell_size = 40.0;
    original.view_mut(root).is_root_hierarchy = true;
    original.node_state[4].graph = Some(root);
    let entities = original.view(root).entities;
    original.cluster_records.push(ClusterView {
        vessel: Some(1),
        nodes: vec![2, 3].into(),
        ..ClusterView::default()
    });
    original
        .tables
        .clusters
        .get_mut(entities.clusters)
        .insert(1, ClusterId(0));
    original.sequence_records.push(SequenceView {
        vessel: Some(4),
        nodes: vec![5, 6].into(),
        ..SequenceView::default()
    });
    original.sequences_mut(root).insert(4, SequenceId(0));
    original.tree_records.push(TreeView {
        node: 7,
        parent: None,
        children: Default::default(),
        sentinel_edge: Some(2),
        orientation: Some(crate::layout_graph::Direction::Right),
    });
    original
        .tables
        .trees
        .get_mut(entities.trees)
        .insert(Some(0), vec![TreeId(0)].into());
    original.node_state[2].nears.insert(5);
    original.node_state[5].nears.insert(2);
    original.ordered_graph.edges[0].border_radius = Some("8".to_owned());
    original.ordered_graph.edges[0].is_curve = true;
    original
        .edge_routes
        .insert(0, vec![Point { x: 1.0, y: 2.0 }, Point { x: 3.0, y: 4.0 }]);
    let mut cloned = original
        .clone_source_view(root, Some(Cancellation::None))
        .unwrap();
    let view = cloned.view(root);
    assert_eq!(view.nodes, [0, 1, 2]);
    assert_eq!(view.edges, [0, 1]);
    assert_eq!(view.cell_size, 40.0);
    assert!(view.is_root_hierarchy);
    assert_eq!(cloned.cluster_records[0].vessel, Some(1));
    assert_eq!(cloned.cluster_records[0].nodes, [3, 4]);
    assert_eq!(cloned.node_state[3].cluster, Some(ClusterId(0)));
    assert_eq!(cloned.sequence_records[0].vessel, Some(2));
    assert_eq!(cloned.sequence_records[0].nodes, [5, 6]);
    assert_eq!(cloned.node_state[5].sequence, Some(SequenceId(0)));
    assert_eq!(cloned.node_state[3].nears, FastHashSet::from_iter([5]));
    assert_eq!(cloned.node_state[5].nears, FastHashSet::from_iter([3]));
    assert_eq!(cloned.tree_records[0].node, 7);
    assert_eq!(cloned.tree_records[0].sentinel_edge, Some(2));
    assert_eq!(
        cloned.tree_records[0].orientation,
        Some(crate::layout_graph::Direction::Right)
    );
    assert_eq!(
        cloned
            .tables
            .node_to_tree
            .get(view.entities.node_to_tree.unwrap())[&7],
        TreeId(0)
    );
    assert_eq!(cloned.ordered_graph.nodes[0].incident_edges, [0, 1]);
    assert!(cloned.ordered_graph.nodes[7].incident_edges.is_empty());
    assert!(!cloned.ordered_graph.edges[0].is_curve);
    cloned.ordered_graph.edges[0].border_radius = Some("0".to_owned());
    cloned.edge_routes.get_mut(&0).unwrap()[0].x = 99.0;
    assert_eq!(
        original.ordered_graph.edges[0].border_radius.as_deref(),
        Some("8")
    );
    assert_eq!(original.edge_routes[&0][0].x, 1.0);
}

#[test]
fn clone_preserves_shared_inactive_group_vessel_as_hub_spoke() {
    let mut original = arena(4, &[]);
    let root = original.root();
    original.containers_mut(root).clear();
    original.view_mut(root).nodes = vec![0, 1, 2];
    original.node_state[3].graph = None;
    let entities = original.view(root).entities;
    original.cluster_records.push(ClusterView {
        vessel: Some(3),
        nodes: vec![0, 1].into(),
        ..ClusterView::default()
    });
    original
        .tables
        .clusters
        .get_mut(entities.clusters)
        .insert(3, ClusterId(0));
    original.sequence_records.push(SequenceView {
        vessel: Some(3),
        nodes: vec![1, 2].into(),
        ..SequenceView::default()
    });
    original.sequences_mut(root).insert(3, SequenceId(0));
    original
        .tables
        .hubs
        .get_mut(entities.hubs)
        .insert(0, vec![3].into());
    let cloned = original
        .clone_source_view(root, Some(Cancellation::None))
        .unwrap();
    assert_eq!(cloned.view(root).nodes, [0, 1, 2]);
    assert_eq!(cloned.node_state[3].graph, None);
    assert_eq!(
        cloned.cluster_records[0].vessel,
        cloned.sequence_records[0].vessel
    );
    assert_eq!(
        cloned.tables.hubs.get(cloned.view(root).entities.hubs)[&0],
        [3]
    );
}

#[test]
fn clone_rebinds_the_sequence_owner_and_current_and_original_edge_ends() {
    use crate::layout_graph::source_views::SequenceEdgeFacts;

    let mut original = arena(4, &[[3, 0]]);
    let root = original.root();
    original.view_mut(root).nodes = vec![0, 3];
    original.containers_mut(root).insert(None, vec![0, 3]);
    original.sequence_records.push(SequenceView {
        vessel: Some(3),
        nodes: vec![1, 2].into(),
        container: None,
        owner: Some(root),
        abductions: vec![SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 0,
            original_from: Some(1),
            original_to: None,
            current_from: Some(3),
            current_to: Some(0),
        }]
        .into(),
    });
    original.sequences_mut(root).insert(3, SequenceId(0));
    original.sequence_edge_facts.insert(
        0,
        SequenceEdgeFacts {
            styled: true,
            ..SequenceEdgeFacts::default()
        },
    );

    let cloned = original
        .clone_source_view(root, Some(Cancellation::None))
        .unwrap();
    let sequence = &cloned.sequence_records[0];
    let node_id = |slot: usize| cloned.ordered_graph.nodes[slot].id;
    assert_eq!(sequence.owner, Some(cloned.root()));
    assert_eq!(sequence.vessel.map(node_id), Some(4));
    assert_eq!(
        sequence
            .nodes
            .iter()
            .copied()
            .map(node_id)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    let [abduction] = sequence.abductions.as_slice() else {
        panic!("expected one abduction")
    };
    let edge = &cloned.ordered_graph.edges[abduction.edge];
    assert_eq!(edge.id, 101);
    assert_eq!(
        (Some(edge.from), Some(edge.to)),
        (abduction.current_from, abduction.current_to)
    );
    assert_eq!(abduction.original_from.map(node_id), Some(2));
    assert_eq!(abduction.original_to, None);
    assert_eq!(
        (
            abduction.current_from.map(node_id),
            abduction.current_to.map(node_id)
        ),
        (Some(4), Some(1))
    );
    assert!(cloned.sequence_edge_facts[&abduction.edge].styled);
}

#[test]
fn clones_cluster_abductions_as_independent_owned_edge_records() {
    let mut original = arena(3, &[[2, 0]]);
    let root = original.root();
    original.view_mut(root).nodes = vec![0, 2];
    original.containers_mut(root).insert(None, vec![0, 2]);
    original.ordered_graph.roots = vec![0, 2];
    original.node_state[1].cluster = Some(ClusterId(0));
    original.node_state[2].is_cluster_vessel = true;
    original.clusters_mut(root).insert(2, ClusterId(0));
    original.cluster_records.push(ClusterView {
        vessel: Some(2),
        nodes: vec![1].into(),
        arrangement: None,
        abductions: vec![SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 0,
            original_from: Some(1),
            original_to: None,
            current_from: Some(2),
            current_to: Some(0),
        }]
        .into(),
        ..ClusterView::default()
    });

    let mut cloned = original
        .clone_source_view(root, Some(Cancellation::None))
        .unwrap();
    let root = cloned.root();
    let group = &cloned.cluster_records[0];
    let [record] = group.abductions.as_slice() else {
        panic!("expected one abduction");
    };
    let node_id = |slot: usize| cloned.ordered_graph.nodes[slot].id;
    assert_eq!(record.edge, cloned.view(root).edges[0]);
    assert_eq!(record.current_from, group.vessel);
    assert_eq!(record.original_from.map(node_id), Some(2));
    assert_eq!(record.current_from.map(node_id), Some(3));
    assert_eq!(record.current_to.map(node_id), Some(1));

    let child = cloned.new_view();
    cloned.copy_entities_from(child, root);
    let mut scope = cloned.abduct_container_edges(root, None, child);
    assert_eq!(scope, cloned.cluster_records[0].abductions.as_slice());
    assert!(cloned.restore_edge_abductions(root, &mut scope).is_empty());
    assert_eq!(scope[0].original_from, scope[0].current_from);
    assert_ne!(
        scope[0].original_from,
        cloned.cluster_records[0].abductions[0].original_from
    );
    assert_eq!(
        original.cluster_records[0].abductions[0].original_from,
        Some(1)
    );
}

#[test]
fn clone_preserves_raw_route_appearance_and_endpoint_caption_text() {
    use crate::layout_graph::Appearance;
    use crate::layout_graph::source_views::{EdgeEndpointLabels, EdgeRouteMetadata};

    let mut original = arena(2, &[[0, 1]]);
    let root = original.root();
    let metadata = EdgeRouteMetadata {
        appearance: Appearance {
            opacity: Some("0.50".into()),
            stroke: Some("#000".into()),
            stroke_width: Some("04".into()),
            stroke_dash: Some("0".into()),
            animated: Some("false".into()),
        },
        endpoint_text: [Some("".into()), Some("caption".into())],
        label_has_fill: true,
    };
    original.edge_route_metadata.insert(0, metadata.clone());
    original.edge_endpoint_labels.insert(
        0,
        EdgeEndpointLabels::from_authored(
            [None, Some([10.0, 8.0])],
            Some(9),
            [None, Some("caption")],
        ),
    );

    let mut cloned = original
        .clone_source_view(root, Some(Cancellation::None))
        .unwrap();
    assert_eq!(cloned.edge_route_metadata[&0], metadata);
    assert_eq!(cloned.source_edge_stroke_width(0), Some(4));
    cloned
        .edge_route_metadata
        .get_mut(&0)
        .unwrap()
        .appearance
        .stroke_width = Some("4.5".into());
    assert_eq!(cloned.source_edge_stroke_width(0), None);
    assert_eq!(original.edge_route_metadata[&0], metadata);
    cloned.edge_route_metadata.remove(&0);
    assert_eq!(cloned.source_edge_stroke_width(0), Some(9));
}

mod parity;
