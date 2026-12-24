// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/clusters_test.go.

use super::super::{TreeId, TreeView, tests::arena};
use super::*;
use crate::fast_hash::FastHashMap;
use crate::{Point, limits::Cancellation};

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "DistanceClustersParity", limit).unwrap()
}

fn ids(graph: &GraphArena, groups: Vec<Vec<usize>>) -> Vec<Vec<i64>> {
    groups
        .into_iter()
        .map(|members| {
            members
                .into_iter()
                .map(|node| graph.ordered_graph.nodes[node].id)
                .collect()
        })
        .collect()
}

#[test]
fn source_islands_preserve_the_near_seed_and_ordered_members() {
    let mut graph = arena(9, &[[4, 2], [1, 0], [0, 2], [2, 5], [0, 3], [3, 6], [8, 7]]);
    let root = graph.root();
    graph.view_mut(root).cell_size = 58.0;
    let boxes = [
        [58.0, 116.0, 50.0, 57.0],
        [-58.0, 116.0, 56.0, 45.0],
        [174.0, 174.0, 52.0, 55.0],
        [290.0, 116.0, 58.0, 49.0],
        [174.0, 348.0, 54.0, 50.0],
        [174.0, 58.0, 53.0, 44.0],
        [290.0, -58.0, 44.0, 54.0],
        [522.0, 174.0, 57.0, 49.0],
        [522.0, 0.0, 47.0, 56.0],
    ];
    for (slot, (id, [x, y, width, height])) in [3, 9, 11, 4, 5, 6, 8, 7, 10]
        .into_iter()
        .zip(boxes)
        .enumerate()
    {
        let node = &mut graph.ordered_graph.nodes[slot];
        node.id = id;
        node.width = width;
        node.height = height;
        graph.node_state[slot].top_left = Some(Point { x, y });
    }
    graph.node_state[4].nears.insert(7);
    graph.node_state[7].nears.insert(4);
    let mut guard = work(1_000_000_000);
    let groups = graph
        .distance_islands(root, 3.0 * graph.view(root).cell_size, &mut guard)
        .unwrap()
        .unwrap();
    assert_eq!(
        ids(&graph, groups),
        [vec![3, 4, 5, 6, 8, 9, 11], vec![7, 10]]
    );
    assert_eq!(guard.used(), 215);
}

fn near_tree(depth: usize) -> GraphArena {
    let mut graph = arena(3, &[[1, 2]]);
    let root = graph.root();
    graph.view_mut(root).edges.clear();
    graph.ordered_graph.nodes[1].incident_edges.clear();
    graph.ordered_graph.nodes[2].incident_edges.clear();
    for (slot, x) in [0.0, 980.0, 1000.0].into_iter().enumerate() {
        graph.node_state[slot].top_left = Some(Point { x, y: 0.0 });
    }
    graph.node_state[0].nears.insert(1);
    graph.node_state[1].nears.insert(0);
    for level in 0..=depth {
        graph.tree_records.push(TreeView {
            node: 1,
            parent: level.checked_sub(1).map(TreeId),
            children: (level < depth)
                .then_some(TreeId(level + 1))
                .into_iter()
                .collect(),
            sentinel_edge: (level == 0).then_some(0),
            orientation: None,
        });
    }
    graph.replace_node_to_tree(root, FastHashMap::from_iter([(1, TreeId(depth))]));
    graph
}

#[test]
fn source_islands_charge_every_tree_near_parent_and_reject_at_the_exact_limit() {
    let mut counts = Vec::new();
    for depth in [0, 1, 128] {
        let graph = near_tree(depth);
        let mut guard = work(1_000_000_000);
        let groups = graph
            .distance_islands(graph.root(), 30.0, &mut guard)
            .unwrap()
            .unwrap();
        assert_eq!(ids(&graph, groups), [vec![1], vec![2, 3]]);
        counts.push(guard.used());
    }
    assert_eq!(counts, [38, 39, 166]);
    assert_eq!(counts[2] - counts[0], 128);

    let graph = near_tree(128);
    let mut guard = work(counts[2] - 1);
    assert!(matches!(
        graph.distance_islands(graph.root(), 30.0, &mut guard),
        Err(Error::WorkLimit)
    ));
    assert_eq!(guard.used(), counts[2]);
}
