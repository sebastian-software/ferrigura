// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/loops/loops.go (ComputeOffsets, UpdateOffsets).

use serde::{Deserialize, Serialize};

use crate::layout_graph::{
    LayoutGraph,
    source_views::{GraphArena, ViewId},
};
use crate::route_output::Anchor;
use crate::routing::source_loop_offsets;
use crate::{Edge, Error, Graph, NodeGeometry, Point};

use super::{measured_shape_kind, modifier_extent};

pub(in crate::source_engine) fn apply_to_view(arena: &mut GraphArena, view: ViewId) {
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        update_offsets(arena, node);
    }
}

fn update_offsets(arena: &mut GraphArena, slot: usize) {
    let node = &arena.ordered_graph.nodes[slot];
    let loops: Vec<_> = node
        .incident_edges
        .iter()
        .filter_map(|&edge_id| {
            let edge = &arena.ordered_graph.edges[edge_id];
            (edge.from == edge.to).then_some((edge_id, edge))
        })
        .collect();
    if loops.is_empty() {
        arena.node_state[slot].loop_offsets = None;
        return;
    }

    let Point { x, y } = arena.node_state[slot]
        .top_left
        .unwrap_or(Point { x: 0.0, y: 0.0 });
    let body = NodeGeometry {
        id: String::new(),
        x,
        y,
        width: node.width,
        height: node.height,
    };
    let edges: Vec<_> = loops
        .iter()
        .map(|&(_, edge)| Edge {
            id: String::new(),
            source: String::new(),
            target: String::new(),
            source_arrow: edge.source_arrow,
            target_arrow: edge.target_arrow,
            label: edge
                .label
                .as_ref()
                .map_or_else(String::new, |_| "label".to_owned()),
            label_width: edge.label.as_ref().map_or(0.0, |label| label.width),
            label_height: edge.label.as_ref().map_or(0.0, |label| label.height),
        })
        .collect();
    let modifier = modifier_extent(
        measured_shape_kind(node.shape),
        node.packing_decoration.is_3d,
        node.packing_decoration.is_multiple,
    );
    arena.node_state[slot].loop_offsets = Some(source_loop_offsets(
        &body,
        &edges,
        node.shape.into(),
        arena.node_state[slot].separate_loop_corners,
        modifier,
    ));
    for (edge_id, edge) in loops {
        if edge.label.is_some() {
            arena.edge_labels.entry(edge_id).or_default().anchor = Some(Anchor::OutsideTopCenter);
        }
        arena.edge_routes.remove(&edge_id);
    }
}

/// A stage fixture using the same measured input adapter as the layout tool.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopScenario {
    graph: Graph,
    top_left: Vec<Option<Point>>,
    separate_corners: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    loop_offsets: Vec<Option<[f64; 4]>>,
    top_left: Vec<Option<Point>>,
    loop_label_positions: Vec<bool>,
}

impl LoopScenario {
    pub(in crate::source_engine) fn run(self) -> Result<impl Serialize, Error> {
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&self.graph)?);
        let root = arena.root();
        if self.top_left.len() != arena.node_state.len() {
            return Err(Error::InvalidGraph);
        }
        super::super::apply_prescale(&mut arena, root);
        for (state, top_left) in arena.node_state.iter_mut().zip(self.top_left) {
            state.top_left = top_left;
            state.separate_loop_corners = self.separate_corners;
        }
        apply_to_view(&mut arena, root);
        Ok(Observation {
            loop_offsets: arena
                .node_state
                .iter()
                .map(|state| state.loop_offsets)
                .collect(),
            top_left: arena
                .node_state
                .iter()
                .map(|state| state.top_left)
                .collect(),
            loop_label_positions: arena
                .view(root)
                .edges
                .iter()
                .map(|edge| {
                    arena
                        .edge_labels
                        .get(edge)
                        .is_some_and(|label| label.anchor == Some(Anchor::OutsideTopCenter))
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_offsets_after_last_loop_is_reconnected() {
        let graph: Graph = serde_json::from_str(r#"{
          "nodes": [
            {"id":"host","isGroup":false,"shape":"rect","width":100,"height":70,"label":"","labelWidth":0,"labelHeight":0},
            {"id":"other","isGroup":false,"shape":"rect","width":80,"height":60,"label":"","labelWidth":0,"labelHeight":0}
          ],
          "edges": [{"id":"loop","source":"host","target":"host","sourceArrow":false,"targetArrow":false,"label":"","labelWidth":0,"labelHeight":0}]
        }"#).unwrap();
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph).unwrap());
        update_offsets(&mut arena, 0);
        assert!(
            arena.node_state[0]
                .loop_offsets
                .unwrap()
                .iter()
                .any(|&value| value > 0.0)
        );
        assert_eq!(arena.node_state[0].top_left, None);

        arena.ordered_graph.edges[0].from = 1;
        arena.ordered_graph.nodes[1].incident_edges.push(0);
        let route = [Point { x: 5.0, y: 8.0 }, Point { x: 55.0, y: 8.0 }];
        arena.edge_routes.insert(0, route.to_vec());
        update_offsets(&mut arena, 0);
        assert_eq!(arena.node_state[0].loop_offsets, None);
        assert_eq!(arena.node_state[0].top_left, None);
        assert_eq!(arena.edge_routes[&0], route);
    }
}
