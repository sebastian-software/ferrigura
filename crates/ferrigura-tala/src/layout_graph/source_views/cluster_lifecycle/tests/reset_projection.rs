// SPDX-License-Identifier: MPL-2.0
// Source cases: D2 b463ea5, internal/grouping/lifecycle_reset_test.go.

use super::{ClusterId, ClusterView, GraphArena, SourceEdgeAbduction, arena};
use serde_json::json;

fn observe(graph: &GraphArena, name: &str, children: &[usize]) {
    let view = graph.root();
    let id = |slot: usize| graph.ordered_graph.nodes[slot].id;
    let active: Vec<_> = graph.view(view).nodes.iter().copied().map(id).collect();
    let rows: Vec<_> = children
        .iter()
        .map(|&container| {
            let members: Vec<_> = graph.containers(view)[&Some(container)]
                .iter()
                .copied()
                .map(id)
                .collect();
            json!([id(container), members])
        })
        .collect();
    let nodes: Vec<_> = graph
        .node_state
        .iter()
        .enumerate()
        .map(|(slot, state)| {
            let mut near: Vec<_> = state.nears.iter().copied().map(id).collect();
            near.sort_unstable();
            json!([
                id(slot),
                state.graph == Some(view),
                graph.ordered_graph.nodes[slot].parent.map(id),
                state.is_cluster_vessel,
                state.cluster.is_some(),
                near
            ])
        })
        .collect();
    let ends: Vec<_> = graph
        .ordered_graph
        .edges
        .iter()
        .map(|edge| [id(edge.from), id(edge.to)])
        .collect();
    println!(
        "TALA_SOURCE_RESET_PROJECTION {}",
        json!([name, active, rows, nodes, ends, graph.clusters(view).len()])
    );
}

#[test]
fn source_reset_clusters_matches_the_present_legacy_objects() {
    let [
        ordinary,
        stale,
        survivor,
        member,
        mismatched,
        vessel_a,
        vessel_b,
        outer,
        nested,
        _,
        empty,
    ] = std::array::from_fn(|index| index);
    let mut graph = arena(11, &[[vessel_a, ordinary], [ordinary, vessel_a]]);
    let view = graph.root();
    graph.view_mut(view).nodes = Vec::with_capacity(12);
    graph
        .view_mut(view)
        .nodes
        .extend([ordinary, vessel_a, stale, vessel_b, vessel_a, survivor]);
    let children = graph.containers_mut(view);
    children.clear();
    let mut outer_children = Vec::with_capacity(10);
    outer_children.extend([ordinary, vessel_b, stale, vessel_a, survivor, vessel_b]);
    children.insert(Some(outer), outer_children);
    children.insert(Some(nested), vec![vessel_a, ordinary]);
    children.insert(Some(empty), Vec::with_capacity(4));
    let child_storage = [outer, nested, empty].map(|slot| children[&Some(slot)].as_ptr());
    let node_storage = graph.view(view).nodes.as_ptr();
    for node in [vessel_a, vessel_b, stale] {
        graph.node_state[node].is_cluster_vessel = true;
    }
    graph.ordered_graph.nodes[vessel_a].parent = Some(outer);
    graph.ordered_graph.nodes[vessel_b].parent = Some(nested);
    graph.node_state[member].cluster = Some(ClusterId(0));
    graph.node_state[mismatched].cluster = Some(ClusterId(2));
    graph.node_state[vessel_a].nears.extend([member, ordinary]);
    graph.node_state[member].nears.insert(vessel_a);
    graph.node_state[ordinary].nears.insert(vessel_a);
    graph.cluster_records.push(ClusterView {
        owner: Some(view),
        vessel: Some(vessel_a),
        nodes: vec![member, mismatched].into(),
        abductions: vec![
            SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge: 0,
                original_from: Some(member),
                original_to: None,
                current_from: None,
                current_to: None,
            },
            SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge: 1,
                original_from: None,
                original_to: Some(member),
                current_from: None,
                current_to: None,
            },
        ]
        .into(),
        ..ClusterView::default()
    });
    graph.cluster_records.push(ClusterView {
        owner: Some(view),
        vessel: Some(vessel_b),
        ..ClusterView::default()
    });
    graph.cluster_records.push(ClusterView {
        owner: Some(view),
        ..ClusterView::default()
    });
    graph
        .clusters_mut(view)
        .extend([(vessel_a, ClusterId(0)), (vessel_b, ClusterId(1))]);

    graph.reset_clusters(view);

    assert_eq!(graph.view(view).nodes, [ordinary, stale, survivor]);
    let children = graph.containers(view);
    assert_eq!(children[&Some(outer)], [ordinary, stale, survivor]);
    assert_eq!(children[&Some(nested)], [ordinary]);
    assert_eq!(graph.view(view).nodes.as_ptr(), node_storage);
    assert_eq!(
        [outer, nested, empty].map(|slot| children[&Some(slot)].as_ptr()),
        child_storage
    );
    assert!(children[&Some(empty)].is_empty());
    assert!(graph.clusters(view).is_empty());
    assert_eq!(graph.node_state[member].cluster, None);
    assert_eq!(graph.node_state[mismatched].cluster, Some(ClusterId(2)));
    assert!(graph.node_state[member].nears.is_empty());
    assert!(graph.node_state[ordinary].nears.is_empty());
    assert_eq!(graph.ordered_graph.edges[0].from, member);
    assert_eq!(graph.ordered_graph.edges[1].to, member);
    for vessel in [vessel_a, vessel_b] {
        assert!(graph.node_state[vessel].nears.is_empty());
        assert_eq!(graph.node_state[vessel].graph, None);
        assert_eq!(graph.ordered_graph.nodes[vessel].parent, None);
        assert!(!graph.node_state[vessel].is_cluster_vessel);
    }
    assert_eq!(graph.node_state[stale].graph, Some(view));
    assert!(graph.node_state[stale].is_cluster_vessel);
    observe(&graph, "present legacy objects", &[outer, nested, empty]);
}

#[test]
fn source_reset_clusters_preserves_order_when_one_vessel_is_retired() {
    let [ordinary, vessel, stale, outer] = [0, 1, 2, 3];
    let mut graph = arena(4, &[]);
    let view = graph.root();
    graph.node_state[vessel].is_cluster_vessel = true;
    graph.ordered_graph.nodes[vessel].parent = Some(outer);
    graph.cluster_records.push(ClusterView {
        owner: Some(view),
        vessel: Some(vessel),
        ..ClusterView::default()
    });
    graph.clusters_mut(view).insert(vessel, ClusterId(0));
    graph.view_mut(view).nodes = vec![ordinary, vessel, stale, vessel];
    graph.containers_mut(view).clear();
    graph
        .containers_mut(view)
        .insert(Some(outer), vec![vessel, ordinary, stale, vessel]);

    let node_storage = graph.view(view).nodes.as_ptr();
    let child_storage = graph.containers(view)[&Some(outer)].as_ptr();

    graph.reset_clusters(view);

    assert_eq!(graph.view(view).nodes, [ordinary, stale]);
    assert_eq!(graph.view(view).nodes.as_ptr(), node_storage);
    assert_eq!(graph.containers(view)[&Some(outer)].as_ptr(), child_storage);
    assert_eq!(graph.containers(view)[&Some(outer)], [ordinary, stale]);
    assert_eq!(graph.node_state[stale].graph, Some(view));
    assert_eq!(graph.node_state[vessel].graph, None);
    assert_eq!(graph.ordered_graph.nodes[vessel].parent, None);
    assert!(!graph.node_state[vessel].is_cluster_vessel);
    assert!(graph.clusters(view).is_empty());
    observe(&graph, "one retired vessel", &[outer]);
}

// A nil-valued Go map entry leaves its key untouched. The corresponding
// Rust graph contains the same marked node with no cluster table entry.
#[test]
fn source_reset_clusters_without_entries_preserves_a_stale_marker() {
    let mut graph = arena(1, &[]);
    let view = graph.root();
    let stale = 0;
    graph.node_state[stale].is_cluster_vessel = true;
    let node_storage = graph.view(view).nodes.as_ptr();
    let child_storage = graph.containers(view)[&None].as_ptr();

    graph.reset_clusters(view);

    assert_eq!(graph.view(view).nodes, [stale]);
    assert_eq!(graph.view(view).nodes.as_ptr(), node_storage);
    assert_eq!(graph.containers(view)[&None].as_ptr(), child_storage);
    assert_eq!(graph.node_state[stale].graph, Some(view));
    assert!(graph.node_state[stale].is_cluster_vessel);
    assert!(graph.clusters(view).is_empty());
    observe(&graph, "no entries", &[]);
}
