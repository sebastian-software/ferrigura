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
