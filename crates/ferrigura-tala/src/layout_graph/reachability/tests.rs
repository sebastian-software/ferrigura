use std::convert::Infallible;

use super::*;
use crate::layout_graph::LayoutGraph;
use crate::{Edge, Graph, Node};

#[test]
fn graph_splitting_preserves_incident_breadth_first_and_authored_edge_order() {
    let graph = measured(4, &[(0, 1), (2, 3)], None);
    let groups = graph.flat_components();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].nodes, [0, 1]);
    assert_eq!(groups[1].nodes, [2, 3]);

    let graph = measured(8, &[(0, 1), (1, 2), (0, 3), (4, 5)], None);
    let groups = graph.flat_components();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].nodes, [0, 1, 3, 2]);
    assert_eq!(groups[0].edges, [0, 1, 2]);
    assert_eq!(groups[1].nodes, [4, 5]);
    assert_eq!(groups[1].edges, [3]);
    assert_eq!(groups[2].nodes, [6]);
    assert_eq!(groups[3].nodes, [7]);
}

#[test]
fn graph_splitting_only_follows_nears_when_included() {
    let mut nears = Nears::new();
    for (a, b) in [(0, 1), (1, 2), (2, 3)] {
        assert!(nears.add(Some(a), Some(b)));
    }

    let starts = [0, 1, 2, 3];
    let groups = split(starts, [], |node| nears.neighbors(node));
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].nodes, starts);
    assert!(groups[0].edges.is_empty());

    let groups = split(starts, [], |_| []);
    assert_eq!(groups.len(), 4);
    for (group, node) in groups.into_iter().zip(starts) {
        assert_eq!(group.nodes, [node]);
        assert!(group.edges.is_empty());
    }
}

#[test]
fn graph_splitting_deduplicates_records_and_keeps_distinct_parallel_edges() {
    let groups = split([0, 1], [(0, 0, 1), (0, 0, 1)], |node| [1 - node]);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].edges, [0]);

    let groups = split([0, 1], [(0, 0, 1), (1, 0, 1), (0, 0, 1)], |node| [1 - node]);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].edges, [0, 1]);
}

#[test]
fn splitting_retains_a_cross_component_edge_in_both_owning_views() {
    let groups = split([0, 1], [(0, 0, 1), (0, 0, 1)], |_| []);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].edges, [0]);
    assert_eq!(groups[1].edges, [0]);
}

#[test]
fn reachable_nodes_follow_edges_through_connected_and_cyclic_components() {
    let graph = measured(6, &[(0, 1), (3, 4), (4, 5), (3, 5)], None);
    assert_eq!(edge_reachable(&graph, 0), [0, 1]);
    assert_eq!(edge_reachable(&graph, 2), [2]);
    assert_eq!(edge_reachable(&graph, 3), [3, 4, 5]);
}

#[test]
fn edge_reachability_does_not_implicitly_walk_containers() {
    let graph = measured(6, &[(0, 1), (2, 3), (4, 5)], Some((1, 2)));
    assert_eq!(graph.nodes[2].parent, Some(1));
    assert_eq!(edge_reachable(&graph, 0), [0, 1]);
    assert_eq!(edge_reachable(&graph, 1), [1, 0]);
    assert_eq!(edge_reachable(&graph, 2), [2, 3]);
    assert_eq!(edge_reachable(&graph, 3), [3, 2]);
}

#[test]
fn near_reachability_can_be_enabled_per_traversal() {
    let mut nears = Nears::new();
    nears.add(Some(0), Some(1));
    assert_eq!(
        reachable(0, |node| nears.neighbors(node), |_| true, &mut no_charge).unwrap(),
        [0, 1]
    );
    assert_eq!(reachable(0, |_| [], |_| true, &mut no_charge).unwrap(), [0]);
}

#[test]
fn near_traversal_always_visits_in_entity_id_order() {
    let mut nears = Nears::new();
    for peer in [3, 1, 2] {
        nears.add(Some(0), Some(peer));
    }
    for _ in 0..10 {
        let reached = reachable(0, |node| nears.neighbors(node), |_| true, &mut no_charge).unwrap();
        assert_eq!(reached, [0, 1, 2, 3]);
    }
}

#[test]
fn adding_nears_is_symmetric_idempotent_and_initializes_empty_storage() {
    let mut nears = Nears::new();
    for (a, b) in [(0, 1), (1, 2), (2, 0)] {
        assert!(nears.add(Some(a), Some(b)));
    }
    assert!(!nears.add(Some(0), Some(1)));
    assert!(!nears.add(Some(0), Some(0)));
    assert!(!nears.add(Some(0), None));
    assert!(!nears.add(None, Some(0)));
    assert_eq!(nears.neighbors(0).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(nears.neighbors(1).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(nears.neighbors(2).collect::<Vec<_>>(), [0, 1]);

    let mut empty = Nears::new();
    assert!(empty.neighbors(0).next().is_none());
    assert!(empty.neighbors(1).next().is_none());
    assert!(empty.add(Some(0), Some(1)));
    assert_eq!(empty.neighbors(0).collect::<Vec<_>>(), [1]);
    assert_eq!(empty.neighbors(1).collect::<Vec<_>>(), [0]);
}

fn edge_reachable(graph: &LayoutGraph, start: usize) -> Vec<usize> {
    reachable(
        start,
        |node| incident_neighbors(graph, node),
        |_| true,
        &mut no_charge,
    )
    .unwrap()
}

const fn no_charge() -> Result<(), Infallible> {
    Ok(())
}

fn measured(
    size: usize,
    links: &[(usize, usize)],
    membership: Option<(usize, usize)>,
) -> LayoutGraph {
    LayoutGraph::translate(&Graph {
        direction: None,
        nodes: (0..size)
            .map(|index| Node {
                id: format!("n{index}"),
                parent_id: membership
                    .filter(|&(_, child)| child == index)
                    .map(|(parent, _)| format!("n{parent}")),
                direction: None,
                is_group: membership.is_some_and(|(parent, _)| parent == index),
                shape: "rect".to_owned(),
                width: 5.0,
                height: 5.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: links
            .iter()
            .enumerate()
            .map(|(index, &(source, target))| Edge {
                id: format!("e{index}"),
                source: format!("n{source}"),
                target: format!("n{target}"),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    })
    .unwrap()
}
