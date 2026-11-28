// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/{nears,proximity}_test.go.

use super::super::super::hierarchy_preprocess::ScopedEdge;
use super::*;
use crate::limits::CancelReason;
use crate::{Graph, Node};

struct Fixture {
    graph: LayoutGraph,
    slots: HashMap<i64, usize>,
    named: HashMap<String, i64>,
    scope: Scope,
    abductions: Vec<Abduction>,
}

impl Fixture {
    fn new(wide_children: usize, nested: bool) -> Self {
        let mut measured = Graph {
            direction: None,
            nodes: Vec::new(),
            edges: Vec::new(),
        };
        let mut node = |name: &str, parent: Option<&str>, group: bool| {
            measured.nodes.push(Node {
                id: name.to_owned(),
                parent_id: parent.map(str::to_owned),
                direction: None,
                is_group: group,
                shape: "rect".to_owned(),
                width: 10.0,
                height: 10.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            });
        };
        node("root", None, true);
        node("external", None, false);
        node("another", None, false);
        node("first", Some("root"), false);
        node("second", Some("root"), nested);
        if nested {
            node("inner-first", Some("second"), false);
            node("inner-second", Some("second"), false);
        }
        for index in 0..wide_children {
            node(&format!("child-{index}"), Some("root"), false);
        }
        let graph = LayoutGraph::translate(&measured).unwrap();
        let slots = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(slot, node)| (node.id, slot))
            .collect();
        let named: HashMap<_, _> = graph
            .nodes
            .iter()
            .map(|node| (measured.nodes[node.input_index].id.clone(), node.id))
            .collect();
        let root = named["root"];
        let uncle = named["external"];
        let children = if nested {
            &["first", "inner-first", "inner-second"][..]
        } else {
            &["first", "second"][..]
        };
        let abductions: Vec<_> = children
            .iter()
            .enumerate()
            .map(|(index, name)| Abduction {
                id: i64::try_from(index + 1).unwrap(),
                original_from: Some(named[*name]),
                original_to: None,
                current_from: None,
                current_to: Some(uncle),
            })
            .collect();
        let parent = graph.nodes.iter().find(|node| node.id == root).unwrap();
        let scope = Scope {
            container: Some(root),
            nodes: parent
                .children
                .iter()
                .map(|&slot| graph.nodes[slot].id)
                .collect(),
            edges: abductions
                .iter()
                .filter(|edge| {
                    edge.original_from
                        .is_some_and(|id| id == named["first"] || !nested)
                })
                .map(|edge| ScopedEdge {
                    id: edge.id,
                    from: edge.original_from.unwrap(),
                    to: uncle,
                })
                .collect(),
            abductions: Vec::new(),
        };
        Self {
            graph,
            slots,
            named,
            scope,
            abductions,
        }
    }

    fn run(&self, limit: &mut usize) -> Result<Vec<NodeNears>, Error> {
        assign_nears(
            &self.graph,
            &self.slots,
            &self.scope,
            &self.abductions,
            limit,
        )
    }

    fn assert_siblings(&self, output: &[NodeNears]) {
        let first = self.named["first"];
        let second = self.named["second"];
        for node in output {
            match node.id {
                id if id == first => assert_eq!(node.nears, [second]),
                id if id == second => assert_eq!(node.nears, [first]),
                _ => assert!(node.nears.is_empty()),
            }
        }
    }
}

#[test]
fn nested_edge_endpoints_belong_to_direct_children() {
    let fixture = Fixture::new(0, true);
    let output = fixture.run(&mut 100).unwrap();
    fixture.assert_siblings(&output);
    assert!(
        !output
            .iter()
            .any(|node| node.id == fixture.named["external"])
    );
}

#[test]
fn first_child_can_own_either_endpoint() {
    let mut fixture = Fixture::new(256, false);
    fixture.abductions[0] = Abduction {
        id: 1,
        original_from: Some(fixture.named["second"]),
        original_to: Some(fixture.named["first"]),
        current_from: Some(fixture.named["external"]),
        current_to: Some(fixture.named["another"]),
    };
    let mut work = 100;
    fixture.assert_siblings(&fixture.run(&mut work).unwrap());
    assert_eq!(100 - work, 10);
}

#[test]
fn shallow_endpoints_check_direct_membership_without_an_ancestry_walk() {
    let mut fixture = Fixture::new(128, false);
    fixture.scope.nodes.swap(0, 128);
    fixture.scope.nodes.swap(1, 129);
    let mut work = 300;
    fixture.assert_siblings(&fixture.run(&mut work).unwrap());
    assert_eq!(300 - work, 266);
}

#[test]
fn work_refusal_preserves_the_owned_input() {
    let fixture = Fixture::new(0, false);
    let before = fixture.graph.clone();
    assert_eq!(fixture.run(&mut 1), Err(Error::WorkLimit));
    assert_eq!(before, fixture.graph);
    fixture.assert_siblings(&fixture.run(&mut 100).unwrap());
}

#[test]
fn already_cancelled_assignment_preserves_node_state() {
    let fixture = Fixture::new(0, false);
    let before = fixture.graph.clone();
    let root_scope = Scope {
        nodes: vec![fixture.named["external"]],
        ..Scope::default()
    };
    let mut work = 100;
    let result = assign_nears_with_cancellation(
        &fixture.graph,
        &fixture.slots,
        &root_scope,
        &[],
        &mut work,
        Cancellation::Signal(&|| Some(CancelReason::Cancelled)),
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(work, 100);
    assert_eq!(before, fixture.graph);
}
