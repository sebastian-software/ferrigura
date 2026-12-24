// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Point;
use crate::layout_graph::Arrangement;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, HerdId, SequenceId, SequenceView, SourceEdgeAbduction, tests::arena,
};

#[test]
fn cleanup_restores_visible_members_and_keeps_inactive_group_metadata() {
    let mut graph = arena(7, &[[0, 6], [3, 6]]);
    let root = graph.root();
    graph.view_mut(root).nodes = vec![0, 3, 6];
    graph.containers_mut(root).insert(None, vec![0, 3, 6]);
    let abduction = |edge, member, vessel| SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge,
        original_from: Some(member),
        original_to: None,
        current_from: Some(vessel),
        current_to: None,
    };
    graph.cluster_records.push(ClusterView {
        owner: Some(root),
        vessel: Some(0),
        nodes: vec![1, 2].into(),
        abductions: vec![abduction(0, 1, 0)].into(),
        arrangement: Some(Arrangement::Row),
        padding: 16.0,
        ..Default::default()
    });
    graph.sequence_records.push(SequenceView {
        owner: Some(root),
        vessel: Some(3),
        nodes: vec![4, 5].into(),
        abductions: vec![abduction(1, 5, 3)].into(),
        ..Default::default()
    });
    graph.clusters_mut(root).insert(0, ClusterId(0));
    graph.sequences_mut(root).insert(3, SequenceId(0));
    graph.node_state[0].is_cluster_vessel = true;
    graph.node_state[0].top_left = Some(Point { x: 10.0, y: 20.0 });
    graph.ordered_graph.nodes[0].height = 30.0;
    graph.node_state[3].top_left = Some(Point { x: 500.0, y: 80.0 });
    graph.ordered_graph.nodes[4].width = 80.0;
    graph.node_state[6].nears.extend([0, 3]);
    for vessel in [0, 3] {
        graph.node_state[vessel].nears.insert(6);
    }
    for node in [1, 2, 4, 5, 6] {
        graph.node_state[node].herd = Some(HerdId(0));
    }

    graph.cleanup_source_groups(root).unwrap();
    assert_eq!(graph.view(root).nodes, [6, 1, 2, 4, 5]);
    assert_eq!(graph.containers(root)[&None], [6, 1, 2, 4, 5]);
    assert_eq!(
        graph
            .ordered_graph
            .edges
            .iter()
            .map(|edge| edge.from)
            .collect::<Vec<_>>(),
        [1, 5]
    );
    assert_eq!(
        graph.node_state[6].nears,
        [1, 2, 4, 5].into_iter().collect()
    );
    for node in [1, 2, 4, 5] {
        assert_eq!(graph.node_state[node].nears, [6].into_iter().collect());
        assert_eq!(graph.node_state[node].graph, Some(root));
        assert_eq!(graph.node_state[node].herd, None);
    }
    assert_eq!(graph.node_state[6].herd, None);
    assert_eq!(
        graph.node_state[1].top_left,
        Some(Point { x: 10.0, y: 30.0 })
    );
    assert_eq!(
        graph.node_state[2].top_left,
        Some(Point { x: 36.0, y: 30.0 })
    );
    assert_eq!(
        graph.node_state[4].top_left,
        Some(Point { x: 500.0, y: 80.0 })
    );
    assert_eq!(
        graph.node_state[5].top_left,
        Some(Point {
            x: 500.0 + sequence_advance(80.0),
            y: 80.0
        })
    );
    assert_eq!(graph.node_state[0].graph, None);
    assert_eq!(graph.node_state[3].graph, None);
    assert!(graph.node_state[0].is_cluster_vessel);
    assert_eq!(graph.clusters(root)[&0], ClusterId(0));
    assert_eq!(graph.sequences(root)[&3], SequenceId(0));
}

#[test]
fn reset_retires_vessels_and_keeps_survivor_and_incidence_order() {
    for count in [1, 2, 10, 100] {
        let edges: Vec<_> = (0..count)
            .flat_map(|index| [[index * 3 + 2, count * 3], [count * 3, index * 3 + 2]])
            .collect();
        let mut graph = arena(count * 3 + 1, &edges);
        let root = graph.root();
        let peer = graph.new_view();
        let entities = graph.view(root).entities;
        let outside = count * 3;
        graph.ordered_graph.nodes[outside].id = 9_999;
        for index in 0..count {
            let member = index * 3;
            let survivor = member + 1;
            let vessel = member + 2;
            let from = index * 2;
            let to = from + 1;
            let id = ClusterId(index);
            graph.node_state[member].cluster = Some(id);
            graph.node_state[survivor].cluster = Some(ClusterId(count));
            graph.node_state[vessel].is_cluster_vessel = true;
            graph.node_state[vessel].nears.extend([member, outside]);
            graph.node_state[member].nears.insert(vessel);
            graph.node_state[survivor].nears.insert(vessel);
            graph.node_state[outside].nears.insert(vessel);
            graph.ordered_graph.nodes[vessel].parent = Some(outside);
            graph.cluster_records.push(ClusterView {
                vessel: Some(vessel),
                nodes: vec![member, survivor].into(),
                arrangement: None,
                abductions: vec![
                    SourceEdgeAbduction {
                        identity: SourceEdgeAbduction::new_identity(),
                        edge: from,
                        original_from: Some(member),
                        original_to: None,
                        current_from: Some(vessel),
                        current_to: Some(outside),
                    },
                    SourceEdgeAbduction {
                        identity: SourceEdgeAbduction::new_identity(),
                        edge: to,
                        original_from: None,
                        original_to: Some(member),
                        current_from: Some(outside),
                        current_to: Some(vessel),
                    },
                ]
                .into(),
                ..ClusterView::default()
            });
            graph
                .tables
                .clusters
                .get_mut(entities.clusters)
                .insert(vessel, id);
            graph.view_mut(root).nodes.push(vessel);
        }
        graph.cluster_records.push(ClusterView {
            vessel: None,
            nodes: Default::default(),
            abductions: Default::default(),
            arrangement: None,
            ..ClusterView::default()
        });
        graph
            .containers_mut(root)
            .insert(Some(outside), (0..count * 3).rev().collect());
        graph.copy_entities_from(peer, root);
        let saved_edge_order = graph.view(root).edges.clone();
        let saved_node_storage = graph.view(root).nodes.as_ptr();
        let saved_child_storage = graph.containers(root)[&Some(outside)].as_ptr();

        graph.reset_clusters(root);
        let id = |slot: usize| graph.ordered_graph.nodes[slot].id;
        let survivors: Vec<_> = (0..count * 3).filter(|index| index % 3 != 2).collect();
        let mut root_nodes = survivors.clone();
        root_nodes.push(outside);
        assert_eq!(graph.view(root).nodes, root_nodes);
        assert_eq!(graph.view(root).nodes.as_ptr(), saved_node_storage);
        assert_eq!(graph.view(root).edges, saved_edge_order);
        assert_eq!(graph.containers(root)[&None], root_nodes);
        assert_eq!(
            graph.containers(peer)[&Some(outside)],
            survivors.into_iter().rev().collect::<Vec<_>>()
        );
        assert_eq!(
            graph.containers(peer)[&Some(outside)].as_ptr(),
            saved_child_storage
        );
        assert!(graph.clusters(peer).is_empty());
        assert!(graph.node_state[outside].nears.is_empty());
        for index in 0..count {
            let member = index * 3;
            let survivor = member + 1;
            let vessel = member + 2;
            assert_eq!(graph.node_state[member].cluster, None);
            assert_eq!(graph.node_state[survivor].cluster, Some(ClusterId(count)));
            assert!(graph.node_state[member].nears.is_empty());
            assert!(graph.node_state[survivor].nears.is_empty());
            assert!(graph.node_state[vessel].nears.is_empty());
            assert_eq!(graph.node_state[vessel].graph, None);
            assert_eq!(graph.ordered_graph.nodes[vessel].parent, None);
            assert!(!graph.node_state[vessel].is_cluster_vessel);
            assert_eq!(
                graph.ordered_graph.nodes[member].incident_edges,
                [2 * index, 2 * index + 1]
            );
            let first = &graph.ordered_graph.edges[2 * index];
            let second = &graph.ordered_graph.edges[2 * index + 1];
            assert_eq!(
                [id(first.from), id(first.to), id(second.from), id(second.to)],
                [id(member), 9_999, 9_999, id(member)]
            );
        }
    }
}

mod reset_projection;

mod reset_raw;
