// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{label_counts,edge_length_runtime,symmetry}_test.go.

use super::{EndpointId, IncidentEdge, LabeledPairs};
use crate::layout_graph::placement_frames::{FrameAbduction, FrameDescendant, RelativeBody};
use crate::sizeless::Work;
use crate::sizeless::sized_cost::EdgeCost;
use crate::{Edge, Graph, Node, NodeGeometry, Point};

#[test]
fn labeled_pairs_count_replacement_ids_and_clear_reused_scratch() {
    for (edges, digest) in [
        (0, 0xcbf2_9ce4_8422_2325),
        (1, 0xaf63_bc4c_8601_b62c),
        (5, 0x6f5e_9eb6_f92a_3e85),
        (40, 0x37fd_232b_cbe2_5ef1),
        (64, 0xd7f5_4cad_5a9e_7d0f),
        (65, 0xd2e6_2e36_a058_15f6),
        (100, 0xb1de_3420_ce73_3632),
        (200, 0xe815_dedb_48f2_9893),
    ] {
        let positions: Vec<_> = (0..7)
            .map(|index| body(i64::from(index + 2), f64::from(index * 30), 50.0, 10.0))
            .collect();
        let mut incident: Vec<_> = (0..edges)
            .map(|index| {
                let outgoing = index % 3 != 0;
                let neighbor = if outgoing { index * 3 } else { index * 5 } % 7;
                IncidentEdge {
                    index,
                    neighbor,
                    directed: false,
                    outgoing,
                    labeled: index % 4 != 3,
                    paired_labels: 0,
                }
            })
            .collect();
        let replacements: Vec<_> = incident
            .iter()
            .enumerate()
            .map(|(index, edge)| {
                let original = &positions[edge.neighbor];
                (index % 5 == 0).then(|| NodeGeometry {
                    width: 1.0,
                    height: 1.0,
                    ..original.clone()
                })
            })
            .collect();
        let pair = |slot: usize, edge: IncidentEdge| {
            let peer = replacements[slot]
                .as_ref()
                .unwrap_or(&positions[edge.neighbor]);
            [
                EndpointId::Entity(1),
                EndpointId::Entity(peer.id.parse().unwrap()),
            ]
        };
        let mut reference = std::collections::HashMap::new();
        for (slot, &edge) in incident.iter().enumerate().filter(|(_, edge)| edge.labeled) {
            *reference.entry(pair(slot, edge)).or_insert(0) += 1;
        }
        let mut scratch = LabeledPairs::default();
        for _ in 0..2 {
            scratch.recount(&mut incident, pair);
            assert_eq!(incident.len(), edges);
            for (slot, &edge) in incident.iter().enumerate() {
                let expected = if edge.labeled {
                    reference[&pair(slot, edge)]
                } else {
                    0
                };
                assert_eq!(edge.paired_labels, expected, "{edges} edges, slot {slot}");
            }
            let actual = incident
                .iter()
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, edge| {
                    (hash ^ u64::from(edge.paired_labels)).wrapping_mul(0x100_0000_01b3)
                });
            assert_eq!(actual, digest);
        }
    }
}

#[test]
fn node_edge_length_counts_every_parallel_label() {
    let nodes = [body(1, 0.0, 0.0, 10.0), body(2, 0.0, 100.0, 10.0)];
    for (count, go_labeled, go_unlabeled) in [(127, 31_369.0, 15_240.0), (128, 31_744.0, 15_360.0)]
    {
        let mut graph = fixture(
            &nodes,
            (0..count).map(|index| edge(index, 1, 2, "edge", (false, false))),
        );
        let score = |graph: &Graph| {
            let mut scorer = EdgeCost::new(graph, &nodes, 10.0, &[0, 1]).unwrap();
            scorer.turn_cost = 1.0;
            scorer.score(0, &nodes, &mut Work::new(u64::MAX)).unwrap()
        };
        let labeled = score(&graph);
        for edge in &mut graph.edges {
            edge.label.clear();
        }
        let unlabeled = score(&graph);
        assert_eq!(labeled - unlabeled, f64::from(count * count));
        assert_eq!((labeled, unlabeled), (go_labeled, go_unlabeled));
    }
}

#[test]
fn source_arrow_and_reversed_target_arrow_have_identical_direction_cost() {
    let nodes = [body(1, 0.0, 0.0, 40.0), body(2, 200.0, 0.0, 40.0)];
    let score = |connection| {
        let graph = fixture(&nodes, [connection]);
        let scorer = EdgeCost::new(&graph, &nodes, 40.0, &[0, 1]).unwrap();
        let mut work = Work::new(u64::MAX);
        (0..2)
            .map(|node| scorer.score(node, &nodes, &mut work).unwrap())
            .sum::<f64>()
    };
    let source_only = score(edge(0, 1, 2, "", (true, false)));
    let reversed_target = score(edge(0, 2, 1, "", (false, true)));
    assert_eq!(source_only, reversed_target);
    assert_eq!(source_only, 800.0);
}

#[test]
fn rebound_labels_are_grouped_by_the_restored_endpoint() {
    let nodes = [body(1, 0.0, 0.0, 10.0), body(2, 0.0, 100.0, 10.0)];
    let children = [
        RelativeBody {
            id: 3,
            position: Point { x: 0.0, y: 0.0 },
            width: 6.0,
            height: 6.0,
        },
        RelativeBody {
            id: 4,
            position: Point { x: 2.0, y: 0.0 },
            width: 6.0,
            height: 6.0,
        },
    ];
    let descendants = children.map(|body| FrameDescendant {
        owner: 0,
        parent: 1,
        body,
        neighbors: Vec::new(),
    });
    for (first_count, pinned_delta) in [(4, 16.0), (3, 9.0), (2, 0.0), (1, 9.0), (0, 16.0)] {
        let abductions: Vec<_> = (0..4)
            .map(|index| FrameAbduction {
                from: 0,
                to: 1,
                original_from: Some(children[usize::from(index >= first_count)]),
                original_to: None,
            })
            .collect();
        let score = |label| {
            let graph = fixture(
                &nodes,
                (0..4).map(|index| edge(index, 1, 2, label, (false, false))),
            );
            let mut scorer = EdgeCost::new(&graph, &nodes, 10.0, &[0, 1]).unwrap();
            scorer.turn_cost = 1.0;
            scorer
                .set_frames(&[1, 2], &descendants, &abductions)
                .unwrap();
            scorer
                .score_with_direction(0, &nodes, &mut Work::new(u64::MAX), false)
                .unwrap()
        };
        assert_eq!(score("edge") - score(""), pinned_delta);
    }
}

fn fixture(bodies: &[NodeGeometry], edges: impl IntoIterator<Item = Edge>) -> Graph {
    Graph {
        direction: Some("LR".into()),
        nodes: bodies
            .iter()
            .map(|body| Node {
                id: body.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rectangle".into(),
                width: body.width,
                height: body.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges.into_iter().collect(),
    }
}

fn body(id: i64, x: f64, y: f64, size: f64) -> NodeGeometry {
    NodeGeometry {
        id: id.to_string(),
        x,
        y,
        width: size,
        height: size,
    }
}

fn edge(
    id: i32,
    from: i64,
    to: i64,
    text: &str,
    (source_arrow, target_arrow): (bool, bool),
) -> Edge {
    Edge {
        id: id.to_string(),
        source: from.to_string(),
        target: to.to_string(),
        source_arrow,
        target_arrow,
        label: text.into(),
        label_width: if text.is_empty() { 0.0 } else { 28.0 },
        label_height: if text.is_empty() { 0.0 } else { 10.0 },
    }
}
