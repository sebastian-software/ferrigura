// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn place_children_order_places_isolates_before_abducted_neighbors() {
    let edges = [(2, 3), (3, 4), (4, 5)]
        .into_iter()
        .enumerate()
        .map(|(slot, (from, to))| Abduction {
            id: i64::try_from(slot).unwrap(),
            original_from: None,
            original_to: None,
            current_from: Some(from),
            current_to: Some(to),
        })
        .collect::<Vec<_>>();
    assert_eq!(place_children_order(&[1, 2, 3, 4], &edges), [1, 2, 3, 4]);
}

#[test]
fn assign_nears_groups_unconnected_siblings_with_a_shared_uncle() {
    let measured = serde_json::from_value(serde_json::json!({
        "nodes": [
            {"id":"root","shape":"rect","isGroup":true,"width":100,"height":100,"label":"","labelWidth":0,"labelHeight":0},
            {"id":"first","parentId":"root","shape":"rect","isGroup":false,"width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0},
            {"id":"second","parentId":"root","shape":"rect","isGroup":false,"width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0},
            {"id":"uncle","shape":"rect","isGroup":false,"width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0}
        ],
        "edges":[]
    }))
    .unwrap();
    let graph = LayoutGraph::translate(&measured).unwrap();
    let node_slots = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let root = graph.nodes[0].id;
    let first = graph.nodes[1].id;
    let second = graph.nodes[2].id;
    let uncle = graph.nodes[3].id;
    let scope = Scope {
        container: Some(root),
        nodes: vec![first, second],
        ..Scope::default()
    };
    let abductions = [first, second].map(|node| Abduction {
        id: node,
        original_from: Some(node),
        original_to: None,
        current_from: Some(root),
        current_to: Some(uncle),
    });
    let mut work = MAX_NEAR_WORK;
    assert_eq!(
        assign_nears(&graph, &node_slots, &scope, &abductions, &mut work).unwrap(),
        [
            NodeNears {
                id: first,
                nears: vec![second],
                herd: None,
            },
            NodeNears {
                id: second,
                nears: vec![first],
                herd: None,
            },
        ]
    );
}
