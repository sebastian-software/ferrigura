// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length_fanout_test,edge_length_session_test}.go.

use std::cell::Cell;

use super::{EdgeLengthSession, PlacementOrder, Refinement, Work, graph_with_bodies};
use crate::layout_graph::{
    LayoutEdge, LayoutGraph, LayoutNode, Shape, tree_preprocess::TreePreprocess,
};
use crate::limits::Cancellation;
use crate::sizeless::refinement::Compound;
use crate::{Graph, NodeGeometry};

#[test]
fn session_without_done_delegates_full_graph_score_and_polls() {
    let (graph, mut bodies, order, layout_graph) = large_edge_length_graph();
    let topology = TreePreprocess::from_authored(&layout_graph);
    let make = |bodies: &[NodeGeometry]| {
        let mut refinement = Refinement::for_positioned_graph(
            &graph,
            bodies,
            PlacementOrder {
                obstacles: &order,
                entities: &order,
            },
        )
        .unwrap();
        refinement.compound = Some(Compound::new(
            &layout_graph,
            &topology,
            Vec::new(),
            Vec::new(),
        ));
        refinement.configure_compound_scorer().unwrap();
        refinement
    };
    let mut session = EdgeLengthSession::new(&make(&bodies));
    let expected = [
        0x4161_0163_fcf2_4744,
        0x4161_0160_bcf2_4744,
        0x4161_0160_bcf2_4744,
    ];
    for (step, expected) in expected.into_iter().enumerate() {
        bodies[step].x += 13.0;
        bodies[step].y += 7.0;
        for &child in &layout_graph.nodes[step].children {
            bodies[child].x += 13.0;
            bodies[child].y += 7.0;
        }
        let checks = Cell::new(0_u32);
        let poll = || {
            checks.set(checks.get() + 1);
            None
        };
        let ctx = Cancellation::Poll(&poll);
        let got = session
            .score(&make(&bodies), &mut Work::new(u64::MAX), false, ctx)
            .unwrap();
        let session_checks = checks.replace(0);
        let reference = make(&bodies);
        let plain = reference
            .score_with_cancellation(&mut Work::new(u64::MAX), true, ctx)
            .unwrap();
        assert_eq!(got.to_bits(), plain.to_bits());
        assert_eq!(session_checks, checks.get());
        assert!(session.topology.is_none() && session.base.is_none() && session.trial.is_none());
        assert_eq!(got.to_bits(), expected, "step {step}");
        assert_eq!(session_checks, 6_378, "step {step}");
    }
}

fn large_edge_length_graph() -> (Graph, Vec<NodeGeometry>, Vec<usize>, LayoutGraph) {
    let mut positions = vec![(-600.0, -500.0, 400.0, 300.0)];
    let mut parents = vec![None];
    let mut edges = Vec::new();
    let mut labels = Vec::new();
    for i in 0..150_usize {
        let val = u32::try_from(i).unwrap();
        let parent = (i % 25 == 3).then_some(0);
        let (x, y) = if parent.is_some() {
            (
                -580.0 + f64::from(val % 5 * 40),
                -480.0 + f64::from(val % 3 * 30),
            )
        } else {
            (
                f64::from(val % 15 * 60),
                f64::from(val / 15 * 45 + val % 4 * 3),
            )
        };
        positions.push((x, y, 20.0 + f64::from(val % 7), 10.0 + f64::from(val % 3)));
        parents.push(parent);
        if i > 0 {
            if i % 9 == 0 {
                labels.push(edges.len());
            }
            edges.push((i, i + 1));
        }
        if i >= 17 && i % 4 == 1 {
            edges.push((i + 1, i - 16));
        }
    }
    edges.push((0, 1));
    let (mut graph, bodies, order) = graph_with_bodies(&positions, &edges);
    for edge in labels {
        graph.edges[edge].label = "label".to_owned();
        graph.edges[edge].label_width = 20.0;
        graph.edges[edge].label_height = 8.0;
    }
    let mut nodes: Vec<_> = positions
        .iter()
        .enumerate()
        .map(|(index, &(_, _, width, height))| LayoutNode {
            id: if index == 0 {
                1000
            } else {
                i64::try_from(index).unwrap()
            },
            input_index: index,
            absolute_id: index.to_string(),
            parent: parents[index],
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: Shape::Square,
            width,
            height,
            label: None,
        })
        .collect();
    let mut roots = Vec::new();
    for (index, parent) in parents.into_iter().enumerate() {
        if let Some(parent) = parent {
            nodes[parent].children.push(index);
        } else {
            roots.push(index);
        }
    }
    let edges = edges
        .into_iter()
        .enumerate()
        .map(|(edge, (from, to))| {
            nodes[from].incident_edges.push(edge);
            nodes[to].incident_edges.push(edge);
            LayoutEdge {
                id: 0,
                absolute_id: edge.to_string(),
                from,
                to,
                source_arrow: false,
                target_arrow: false,
                reversed_for_layout: false,
                min_width: 0.0,
                min_height: 0.0,
                label: None,
            }
        })
        .collect();
    (
        graph,
        bodies,
        order,
        LayoutGraph {
            direction: None,
            roots,
            nodes,
            edges,
        },
    )
}

#[test]
fn positioned_compound_session_reuses_terms_across_live_source_trials() {
    let (graph, bodies, order, layout_graph) = large_edge_length_graph();
    let topology = TreePreprocess::from_authored(&layout_graph);
    let mut refinement = Refinement::for_positioned_graph(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    refinement.compound = Some(Compound::new(
        &layout_graph,
        &topology,
        Vec::new(),
        Vec::new(),
    ));
    refinement.configure_compound_scorer().unwrap();
    let mut work = Work::new(u64::MAX);
    refinement.score(&mut work).unwrap();
    let mut session = EdgeLengthSession::new(&refinement);
    let mut motions = Vec::new();
    let mut random = crate::go_rand::GoRand::new(1);
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut reuse = 0_usize;
    let moves = |node: usize, dx: f64, dy: f64, slots: &mut [NodeGeometry]| {
        slots[node].x += dx;
        slots[node].y += dy;
        for &child in &layout_graph.nodes[node].children {
            slots[child].x += dx;
            slots[child].y += dy;
        }
    };
    for step in 0..400 {
        match random.int31n(10) {
            action @ 0..=5 => {
                let node = random.int31n(refinement.nodes.len());
                motions.push((node, refinement.nodes[node].clone()));
                if action < 5 {
                    let mut dx = i32::try_from(random.int31n(200)).unwrap() - 100;
                    let dy = i32::try_from(random.int31n(200)).unwrap() - 100;
                    if random.int31n(8) == 0 {
                        dx *= 40;
                    }
                    moves(node, f64::from(dx), f64::from(dy), &mut refinement.nodes);
                } else {
                    refinement.nodes[node].width +=
                        f64::from(i32::try_from(random.int31n(30)).unwrap() - 10);
                }
            }
            6 | 7 => {
                for (node, body) in motions.drain(..).rev() {
                    let current = &refinement.nodes[node];
                    moves(
                        node,
                        body.x - current.x,
                        body.y - current.y,
                        &mut refinement.nodes,
                    );
                    refinement.nodes[node].width = body.width;
                    refinement.nodes[node].height = body.height;
                }
            }
            _ => {}
        }
        let reference = refinement.graph_score(&mut work, true).unwrap();
        if let Some(base) = session.base.as_ref() {
            let (_, geometry, _) = session.state(&refinement);
            let terms = session
                .topology
                .as_ref()
                .unwrap()
                .positioned_terms
                .as_ref()
                .unwrap();
            reuse += terms.reusable_terms(base, &geometry);
        }
        let score = if random.int31n(4) == 0 {
            session.score_base(&refinement, &mut work)
        } else {
            session.score_trial(&refinement, &mut work)
        }
        .unwrap();
        let crossings = session.crossings(&refinement, &mut work).unwrap();
        assert_eq!(
            score.to_bits(),
            reference.edge_length.to_bits(),
            "step {step}"
        );
        assert_eq!(crossings, reference.crossings, "step {step}");
        digest = (digest ^ score.to_bits()).wrapping_mul(0x0100_0000_01b3);
        digest = (digest ^ u64::from(crossings)).wrapping_mul(0x0100_0000_01b3);
    }
    assert!(reuse > 0);
    if cfg!(target_arch = "aarch64") {
        assert_eq!(digest, 0x4303_6387_e0c3_4508);
    } else if cfg!(target_arch = "x86_64") {
        assert_eq!(digest, 0xfee9_9ca9_c0f7_b5c9);
    }
}
