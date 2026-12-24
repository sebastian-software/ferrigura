// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/atomicity_p1_test.go.

use std::sync::{Arc, RwLock};

use serde_json::json;

use super::super::tests::arena;
use super::super::{
    ClusterMap, ClusterView, SequenceView, SourceAbductionId, SourceEdgeAbduction, TopologySlice,
    TreeView, edge_routes::EdgeRoute,
};
use super::*;
use crate::fast_hash::FastHashMap;
use crate::{Point, limits::Cancellation};

fn backing<T>(head: T, tail: T) -> TopologySlice<T>
where
    T: Copy,
{
    TopologySlice::from_initialized_backing(vec![head, tail, tail], 1)
}

fn capture<T: Copy>(slice: &TopologySlice<T>) -> (*const T, usize, usize, Vec<T>) {
    (
        slice.as_ptr(),
        slice.len(),
        slice.capacity(),
        slice.initialized_backing().to_vec(),
    )
}

fn abduction(edge: usize) -> SourceEdgeAbduction {
    SourceEdgeAbduction {
        identity: SourceEdgeAbduction::new_identity(),
        edge,
        original_from: None,
        original_to: None,
        current_from: None,
        current_to: None,
    }
}

#[test]
fn topology_rollback_restores_initialized_group_tree_hub_and_uncle_backings() {
    let mut arena = arena(4, &[[0, 0], [1, 1]]);
    let root = arena.root();
    let entities = arena.view(root).entities;
    let tail_node = 1;
    let tail_tree = TreeId(1);
    let tail_abduction = abduction(1);
    let cluster_vessel = 2;
    let sequence_vessel = 3;
    arena.view_mut(root).nodes = vec![0];
    arena.view_mut(root).edges = vec![0];
    arena.ordered_graph.nodes[0].id = 1;
    arena.ordered_graph.nodes[tail_node].id = 90;
    arena.ordered_graph.nodes[cluster_vessel].id = 2;
    arena.ordered_graph.nodes[sequence_vessel].id = 3;
    for slot in 1..4 {
        arena.node_state[slot].graph = None;
        arena.node_state[slot].top_left = None;
        arena.ordered_graph.nodes[slot].width = 1.0;
        arena.ordered_graph.nodes[slot].height = 1.0;
        arena.ordered_graph.nodes[slot].incident_edges.clear();
    }
    let mut container_nodes = Vec::with_capacity(3);
    container_nodes.push(0);
    arena.containers_mut(root).insert(None, container_nodes);
    arena.cluster_records.push(ClusterView {
        owner: Some(root),
        vessel: Some(cluster_vessel),
        nodes: backing(0, tail_node),
        abductions: backing(abduction(0), tail_abduction),
        ..Default::default()
    });
    arena
        .clusters_mut(root)
        .insert(cluster_vessel, ClusterId(0));
    arena.sequence_records.push(SequenceView {
        owner: Some(root),
        vessel: Some(sequence_vessel),
        nodes: backing(0, tail_node),
        abductions: backing(abduction(0), tail_abduction),
        ..Default::default()
    });
    arena
        .sequences_mut(root)
        .insert(sequence_vessel, SequenceId(0));
    arena.tree_records.extend([
        TreeView {
            node: 0,
            parent: None,
            children: backing(tail_tree, tail_tree),
            sentinel_edge: None,
            orientation: None,
        },
        TreeView {
            node: tail_node,
            parent: None,
            children: Default::default(),
            sentinel_edge: None,
            orientation: None,
        },
    ]);
    arena
        .trees_mut(root)
        .insert(None, backing(TreeId(0), tail_tree));
    arena.replace_node_to_tree(root, FastHashMap::from_iter([(0, TreeId(0))]));
    arena
        .tables
        .hubs
        .get_mut(entities.hubs)
        .insert(0, backing(0, tail_node));
    let common_table = arena
        .tables
        .common_uncle_siblings
        .insert(FastHashMap::from_iter([(
            0,
            Arc::new(backing(0, tail_node)),
        )]));
    arena.view_mut(root).entities.common_uncle_siblings = Some(common_table);
    let peer = arena.new_view();
    arena.copy_entities_from(peer, root);

    let cluster_map_key = |arena: &GraphArena| {
        std::ptr::from_ref(
            arena
                .clusters(peer)
                .get_key_value(&cluster_vessel)
                .unwrap()
                .0,
        )
    };
    let before_cluster_map = cluster_map_key(&arena);
    let cluster_nodes_before = capture(&arena.cluster_records[0].nodes);
    let cluster_abductions_before = capture(&arena.cluster_records[0].abductions);
    let cluster_ids = abduction_ids(&arena.cluster_records[0].abductions);
    let sequence_nodes_before = capture(&arena.sequence_records[0].nodes);
    let sequence_abductions_before = capture(&arena.sequence_records[0].abductions);
    let sequence_ids = abduction_ids(&arena.sequence_records[0].abductions);
    assert_ne!(cluster_ids[0], sequence_ids[0]);
    assert_eq!(&cluster_ids[1..], &[tail_abduction.identity; 2]);
    assert_eq!(&sequence_ids[1..], &[tail_abduction.identity; 2]);
    let tree_children_before = capture(&arena.tree_records[0].children);
    let tree_roots_before = capture(&arena.trees(root)[&None]);
    let hubs_before = capture(&arena.hubs(root)[&0]);
    let common = Arc::clone(&arena.tables.common_uncle_siblings.get(common_table)[&0]);
    let common_before = capture(&common);
    let route_first = Arc::new(RwLock::new(Point { x: 0.0, y: 0.0 }));
    let route_tail = Arc::new(RwLock::new(Point { x: 99.0, y: 99.0 }));
    let route = EdgeRoute::from_shared_source_points(
        vec![
            route_first.clone(),
            route_tail.clone(),
            route_tail.clone(),
            route_tail.clone(),
        ],
        1,
    );
    let route_before = (
        route.as_ptr(),
        route.len(),
        route.capacity(),
        route.initialized_backing().to_vec(),
    );
    arena.edge_routes.insert(0, route);

    let mut work = WorkGuard::new(Cancellation::None, "Topology rollback", 10_000).unwrap();
    let rejected = SnapshotError::InvalidReference("rollback witness");
    let result = arena.topology_transaction(root, &mut work, |arena, _| {
        // The staged graph must expose the complete captured allocation before
        // append; measuring only the restored Vec would miss this condition.
        assert_eq!(
            arena.cluster_records[0].nodes.initialized_backing(),
            [0, 1, 1]
        );
        assert_eq!(
            arena.sequence_records[0].abductions.initialized_backing()[2],
            tail_abduction
        );
        arena.cluster_records[0].nodes.push(tail_node);
        arena.cluster_records[0].abductions.push(tail_abduction);
        arena.sequence_records[0].nodes.push(tail_node);
        arena.sequence_records[0].abductions.push(tail_abduction);
        arena.tree_records[0].children.push(tail_tree);
        arena
            .trees_mut(root)
            .get_mut(&None)
            .unwrap()
            .push(tail_tree);
        arena
            .tables
            .hubs
            .get_mut(entities.hubs)
            .get_mut(&0)
            .unwrap()
            .push(tail_node);
        let row = arena
            .tables
            .common_uncle_siblings
            .get_mut(common_table)
            .get_mut(&0)
            .unwrap();
        Arc::make_mut(row).push(tail_node);
        let route = arena.edge_routes.get_mut(&0).unwrap();
        route.edit_shared_source_point(0, Point { x: 123.0, y: 0.0 });
        assert_eq!(route_first.read().unwrap().x, 123.0);
        route.push(Point { x: 5.0, y: 5.0 });
        assert!(!Arc::ptr_eq(&route.source_points()[1], &route_tail));
        assert!(Arc::ptr_eq(&route.source_points()[2], &route_tail));
        arena.cluster_records.push(ClusterView {
            owner: Some(root),
            vessel: Some(tail_node),
            ..Default::default()
        });
        arena.clusters_mut(root).insert(tail_node, ClusterId(1));
        assert_eq!(arena.clusters(peer).get(&tail_node), Some(&ClusterId(1)));
        arena.view_mut(root).entities.clusters = arena
            .tables
            .clusters
            .insert(ClusterMap::from_iter([(cluster_vessel, ClusterId(0))]));
        Err::<(), _>(rejected)
    });
    assert_eq!(result, Err(rejected));
    assert_eq!(arena.view(root).entities.clusters, entities.clusters);
    assert_eq!(arena.view(peer).entities.clusters, entities.clusters);
    assert!(std::ptr::eq(cluster_map_key(&arena), before_cluster_map));
    assert_eq!(
        *arena.clusters(peer),
        ClusterMap::from_iter([(cluster_vessel, ClusterId(0))])
    );
    assert_eq!(
        capture(&arena.cluster_records[0].nodes),
        cluster_nodes_before
    );
    assert_eq!(
        capture(&arena.cluster_records[0].abductions),
        cluster_abductions_before
    );
    assert_eq!(
        capture(&arena.sequence_records[0].nodes),
        sequence_nodes_before
    );
    assert_eq!(
        capture(&arena.sequence_records[0].abductions),
        sequence_abductions_before
    );
    assert_eq!(
        capture(&arena.tree_records[0].children),
        tree_children_before
    );
    assert_eq!(capture(&arena.trees(root)[&None]), tree_roots_before);
    assert_eq!(capture(&arena.hubs(root)[&0]), hubs_before);
    assert_eq!(
        abduction_ids(&arena.cluster_records[0].abductions),
        cluster_ids
    );
    assert_eq!(
        abduction_ids(&arena.sequence_records[0].abductions),
        sequence_ids
    );
    let restored = &arena.tables.common_uncle_siblings.get(common_table)[&0];
    assert!(Arc::ptr_eq(&common, restored));
    assert_eq!(capture(restored), common_before);
    let route_restored = &arena.edge_routes[&0];
    assert_eq!(
        (
            route_restored.as_ptr(),
            route_restored.len(),
            route_restored.capacity()
        ),
        (route_before.0, route_before.1, route_before.2)
    );
    assert_eq!(route_restored.initialized_backing(), route_before.3);
    assert!(Arc::ptr_eq(
        &route_restored.source_points()[0],
        &route_first
    ));
    assert!(
        route_restored.source_points()[1..]
            .iter()
            .all(|point| Arc::ptr_eq(point, &route_tail))
    );
    assert_eq!(*route_first.read().unwrap(), route_before.3[0]);
    assert_eq!(*route_tail.read().unwrap(), route_before.3[1]);

    emit_backing_receipts(&arena, root);
}

fn abduction_ids(
    slice: &TopologySlice<SourceEdgeAbduction>,
) -> Vec<super::super::SourceAbductionId> {
    slice
        .initialized_backing()
        .iter()
        .map(|record| record.identity)
        .collect()
}

fn emit_backing_receipts(arena: &GraphArena, root: ViewId) {
    let node_id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    let emit_nodes = |name, row: &TopologySlice<usize>| {
        let members: Vec<_> = row
            .initialized_backing()
            .iter()
            .copied()
            .map(node_id)
            .collect();
        emit_row(name, row, members);
    };
    let emit_trees = |name, row: &TopologySlice<TreeId>| {
        let members: Vec<_> = row
            .initialized_backing()
            .iter()
            .map(|tree| node_id(arena.tree_records[tree.0].node))
            .collect();
        emit_row(name, row, members);
    };
    let mut abductions = FastHashMap::<SourceAbductionId, usize>::default();
    let mut emit_abductions = |name, row: &TopologySlice<SourceEdgeAbduction>| {
        let records: Vec<_> = row
            .initialized_backing()
            .iter()
            .map(|record| {
                let next = abductions.len();
                let identity = *abductions.entry(record.identity).or_insert(next);
                let edge = &arena.ordered_graph.edges[record.edge];
                json!([identity, node_id(edge.from), node_id(edge.to)])
            })
            .collect();
        emit_row(name, row, records);
    };
    emit_nodes("cluster nodes", &arena.cluster_records[0].nodes);
    emit_abductions("cluster abductions", &arena.cluster_records[0].abductions);
    emit_nodes("sequence nodes", &arena.sequence_records[0].nodes);
    emit_abductions("sequence abductions", &arena.sequence_records[0].abductions);
    emit_trees("tree children", &arena.tree_records[0].children);
    emit_trees("tree roots", &arena.trees(root)[&None]);
    emit_nodes("hubs", &arena.hubs(root)[&0]);
    let common = arena.view(root).entities.common_uncle_siblings.unwrap();
    emit_nodes(
        "common uncles",
        &arena.tables.common_uncle_siblings.get(common)[&0],
    );
    let route = &arena.edge_routes[&0];
    let mut points = FastHashMap::default();
    let slots: Vec<_> = route
        .source_points()
        .iter()
        .map(|point| {
            let next = points.len();
            let identity = *points.entry(Arc::as_ptr(point)).or_insert(next);
            let point = point.read().unwrap();
            json!([
                identity,
                format!("{:016x}", point.x.to_bits()),
                format!("{:016x}", point.y.to_bits())
            ])
        })
        .collect();
    let packet = json!(["route points", route.len(), route.capacity(), slots]);
    println!("TALA_SOURCE_TOPOLOGY_BACKING {packet}");
}

fn emit_row<T>(name: &str, row: &TopologySlice<T>, entries: impl serde::Serialize) {
    let packet = json!([name, row.len(), row.capacity(), entries]);
    println!("TALA_SOURCE_TOPOLOGY_BACKING {packet}");
}
