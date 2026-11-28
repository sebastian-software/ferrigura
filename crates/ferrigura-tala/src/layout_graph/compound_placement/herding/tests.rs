// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::{Graph, Node};

#[test]
fn assign_herds_reconciles_overlapping_groups() {
    let measured = Graph {
        direction: None,
        nodes: [
            ("root", None, true),
            ("a", Some("root"), false),
            ("b", Some("root"), false),
            ("c", Some("root"), false),
            ("first", None, true),
            ("first-cousin", Some("first"), false),
            ("last", None, true),
            ("last-cousin", Some("last"), false),
        ]
        .into_iter()
        .map(|(id, parent, is_group)| Node {
            id: id.into(),
            parent_id: parent.map(str::to_owned),
            direction: None,
            is_group,
            shape: "rect".into(),
            width: 100.0,
            height: 100.0,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect(),
        edges: Vec::new(),
    };
    let mut graph = LayoutGraph::translate(&measured).unwrap();
    // The upstream test supplies these numeric identities directly.
    for (slot, node) in graph.nodes.iter_mut().enumerate() {
        node.id = i64::try_from(slot).unwrap();
    }
    let slots = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let children = Scope {
        container: Some(0),
        nodes: vec![1, 2, 3],
        ..Scope::default()
    };
    let abductions =
        [(1, 5, 4), (2, 5, 4), (2, 7, 6), (3, 7, 6)].map(|(node, cousin, uncle)| Abduction {
            id: 0,
            original_from: Some(node),
            original_to: Some(cousin),
            current_from: None,
            current_to: Some(uncle),
        });

    for (first_wide, last_wide, last_side, expected) in [
        (true, true, HerdSide::Bottom, Some(HerdSide::Top)),
        (true, false, HerdSide::Bottom, Some(HerdSide::Top)),
        (true, false, HerdSide::Top, Some(HerdSide::Bottom)),
        (false, false, HerdSide::Bottom, None),
    ] {
        let fitted = [(4, first_wide), (6, last_wide)].map(|(id, wide)| FittedContainer {
            id,
            width: if wide { 300.0 } else { 100.0 },
            height: 100.0,
        });
        let mut herds = Herds::new(&graph, &slots, &fitted).unwrap();
        herds.complete(Some(4)).unwrap();
        herds.complete(Some(6)).unwrap();
        for (node, side) in [(5, HerdSide::Top), (7, last_side)] {
            let mut assignment = Assignment::new(side);
            assignment.opposite.insert(8);
            herds.assignments.insert(node, assignment);
        }
        herds.assign(&children, &abductions, &mut 1000).unwrap();
        for node in &children.nodes {
            assert_eq!(herds.side(*node), expected);
        }
        assert_eq!(
            herds.assignments[&5].same.len(),
            usize::from(expected == Some(HerdSide::Top))
        );
        assert_eq!(
            herds.assignments[&7].same.len(),
            usize::from(expected == Some(last_side))
        );
    }
}
