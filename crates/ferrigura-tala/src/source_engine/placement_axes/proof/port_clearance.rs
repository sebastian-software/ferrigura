// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/placement_port_clearance_test.go.

use super::*;
use crate::source_engine::placement_axes::ports::preserves_clearance;
use crate::{Edge, Node, limits::WorkGuard};

#[derive(Deserialize)]
struct Receipt {
    ports: Vec<PeerClearance>,
}

#[derive(Deserialize)]
struct PeerClearance {
    before: Peer,
    after: Peer,
    limit: i64,
    used: i64,
    result: bool,
    error: String,
}

#[derive(Deserialize)]
struct Peer {
    id: i64,
    edges: Vec<Incident>,
}

#[derive(Deserialize)]
struct Incident {
    id: i64,
    from: i64,
    to: i64,
    points: Vec<[f64; 2]>,
}

impl Peer {
    fn arena(self) -> (GraphArena, usize) {
        let mut ids = vec![self.id];
        for edge in &self.edges {
            for id in [edge.from, edge.to] {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        let graph = Graph {
            direction: None,
            nodes: ids
                .iter()
                .map(|id| Node {
                    id: id.to_string(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".into(),
                    width: 100.0,
                    height: 100.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: self
                .edges
                .iter()
                .map(|edge| Edge {
                    id: edge.id.to_string(),
                    source: edge.from.to_string(),
                    target: edge.to.to_string(),
                    source_arrow: false,
                    target_arrow: true,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
        };
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph).unwrap());
        for node in &mut arena.ordered_graph.nodes {
            node.id = ids[node.input_index];
        }
        assert_eq!(arena.ordered_graph.edges.len(), self.edges.len());
        for (slot, (edge, record)) in arena
            .ordered_graph
            .edges
            .iter_mut()
            .zip(&self.edges)
            .enumerate()
        {
            assert_eq!(arena.ordered_graph.nodes[edge.from].id, record.from);
            assert_eq!(arena.ordered_graph.nodes[edge.to].id, record.to);
            edge.id = record.id;
            arena.edge_routes.insert(
                slot,
                record
                    .points
                    .iter()
                    .map(|&[x, y]| Point { x, y })
                    .collect::<Vec<_>>(),
            );
        }
        let (peer, node) = arena
            .ordered_graph
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| node.id == self.id)
            .unwrap();
        let incident: Vec<_> = node
            .incident_edges
            .iter()
            .map(|&slot| arena.ordered_graph.edges[slot].id)
            .collect();
        assert_eq!(
            incident,
            self.edges.iter().map(|edge| edge.id).collect::<Vec<_>>()
        );
        (arena, peer)
    }
}

#[test]
fn mixed_peer_clearance_checks_all_pairs_and_charges_source_work() {
    let Receipt { ports } =
        serde_json::from_str(include_str!("../testdata/named-agreement.json")).unwrap();
    assert_eq!(ports.len(), 4);
    for (case, expected) in
        ports
            .into_iter()
            .zip([Ok(true), Ok(false), Ok(false), Err(Error::WorkLimit)])
    {
        let (before, prior) = case.before.arena();
        let (after, next) = case.after.arena();
        let mut guard = WorkGuard::new(Cancellation::None, "test", case.limit).unwrap();
        let actual = preserves_clearance(&before, prior, &after, next, &mut guard);
        assert_eq!(actual, expected);
        assert_eq!(guard.used(), case.used);
        match actual {
            Ok(result) => {
                assert!(case.error.is_empty());
                assert_eq!(result, case.result);
            }
            Err(Error::WorkLimit) => {
                assert!(!case.result);
                assert_eq!(
                    case.error,
                    format!("TALA test work exceeds limit {}", case.limit)
                );
            }
            Err(error) => panic!("unexpected error: {error}"),
        }
    }
}
