// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, you can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use crate::limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS};
use crate::{Graph, Layout, NodeGeometry, Point};
use serde_json::json;

#[test]
fn rejects_missing_routed_container_incidence() {
    let (mut graph, layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [40.0, 50.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
            ("external", None, [690.0, -100.0, 20.0, 20.0]),
        ],
        &[("container", "external", &[[700.0, 30.0], [700.0, -80.0]])],
    );
    graph.nodes[0].incident_edges.clear();
    rejects_without_changing_geometry(&graph, &layout);
}

#[test]
fn rejects_mismatched_descendant_route_inventory() {
    let (graph, layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [40.0, 50.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
        ],
        &[(
            "moving",
            "moving",
            &[[45.0, 150.0], [45.0, 550.0], [55.0, 550.0], [55.0, 150.0]],
        )],
    );
    assert_eq!(
        validate(&graph, &layout.edges, &mut packing_work()),
        Ok(true)
    );
    let mut missing_graph_edge = graph.clone();
    missing_graph_edge.edges.clear();
    rejects_without_changing_geometry(&missing_graph_edge, &layout);
    let mut missing_node_edge = graph;
    missing_node_edge.nodes[2].incident_edges.clear();
    rejects_without_changing_geometry(&missing_node_edge, &layout);
}

#[test]
fn rejects_partial_routes_without_moving_the_container() {
    let (graph, layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("fixed", Some("container"), [80.0, 80.0, 20.0, 20.0]),
            ("moving", Some("container"), [80.0, 160.0, 20.0, 20.0]),
            ("external", None, [900.0, 40.0, 20.0, 20.0]),
            ("other", None, [900.0, 140.0, 20.0, 20.0]),
        ],
        &[
            ("container", "external", &[[720.0, 50.0], [900.0, 50.0]]),
            ("external", "other", &[]),
        ],
    );
    rejects_without_changing_geometry(&graph, &layout);
}

fn rejects_without_changing_geometry(graph: &LayoutGraph, layout: &Layout) {
    let snapshot = serde_json::to_vec(layout).unwrap();
    let storage: Vec<_> = layout
        .edges
        .iter()
        .map(|edge| edge.points.as_ptr())
        .collect();
    assert_eq!(
        validate(graph, &layout.edges, &mut packing_work()),
        Err(Error::InvalidGraph)
    );
    assert_eq!(serde_json::to_vec(layout).unwrap(), snapshot);
    assert!(
        layout
            .edges
            .iter()
            .zip(storage)
            .all(|(edge, before)| edge.points.as_ptr() == before)
    );
}

type Body<'a> = (&'a str, Option<&'a str>, [f64; 4]);
type Wire<'a> = (&'a str, &'a str, &'a [[f64; 2]]);

pub(in crate::placement) fn positioned(
    bodies: &[Body<'_>],
    wires: &[Wire<'_>],
) -> (LayoutGraph, Layout) {
    let nodes: Vec<_> = bodies
        .iter()
        .map(|&(id, parent, [_, _, width, height])| {
            json!({
                "id": id, "parentId": parent, "isGroup": id == "container",
                "shape": "rect", "width": width, "height": height,
                "label": "", "labelWidth": 0, "labelHeight": 0
            })
        })
        .collect();
    let edges: Vec<_> = wires
        .iter()
        .enumerate()
        .map(|(index, &(from, to, _))| {
            json!({
                "id": index.to_string(), "source": from, "target": to,
                "sourceArrow": false, "targetArrow": true,
                "label": "", "labelWidth": 0, "labelHeight": 0
            })
        })
        .collect();
    let graph: Graph = serde_json::from_value(json!({ "nodes": nodes, "edges": edges })).unwrap();
    let layout = Layout {
        nodes: bodies
            .iter()
            .map(|&(id, _, [x, y, width, height])| NodeGeometry {
                id: id.into(),
                x,
                y,
                width,
                height,
            })
            .collect(),
        edges: wires
            .iter()
            .enumerate()
            .map(|(index, &(_, _, points))| EdgeGeometry {
                id: index.to_string(),
                points: points.iter().map(|&[x, y]| Point { x, y }).collect(),
                label: None,
            })
            .collect(),
    };
    (LayoutGraph::translate(&graph).unwrap(), layout)
}

fn packing_work() -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap()
}
