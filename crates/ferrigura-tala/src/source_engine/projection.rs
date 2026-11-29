// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, patch.go and result_validate.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::layout_graph::{
    LayoutGraph,
    source_views::{GraphArena, ViewId},
};
use crate::limits::Cancellation;
use crate::route_output::{Anchor, MAX_RESULT_COORDINATE, RENDER_STROKE_WIDTH, RoutedLabel};
use crate::{EdgeGeometry, Error, Graph, Layout, NodeGeometry, Point};

mod proof;
pub use proof::{SourceProjectionScenario, source_projection_checkpoints};

/// Renderer-facing geometry with the layout-owned D2 presentation fields.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceLayout {
    pub nodes: Vec<SourceNodeGeometry>,
    pub edges: Vec<SourceEdgeGeometry>,
}

impl SourceLayout {
    #[must_use]
    pub fn into_geometry(self) -> Layout {
        Layout {
            nodes: self.nodes.into_iter().map(|node| node.geometry).collect(),
            edges: self.edges.into_iter().map(|edge| edge.geometry).collect(),
        }
    }
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceNodeGeometry {
    #[serde(flatten)]
    pub geometry: NodeGeometry,
    pub caption: Option<SourceNodeCaption>,
    pub icon_position: Option<i8>,
    pub font_size: Option<i32>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceNodeCaption {
    /// Ordinal from D2's label.Position.
    pub position: i8,
    pub size: [u32; 2],
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceEdgeGeometry {
    #[serde(flatten)]
    pub geometry: EdgeGeometry,
    pub caption: Option<SourceEdgeCaption>,
    pub is_curve: bool,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceEdgeCaption {
    pub anchor: Anchor,
    pub percentage: f64,
    pub size: [u32; 2],
}

pub(crate) struct SourceLayoutBindings<'a> {
    authored: &'a Graph,
    node_ids: Vec<i64>,
    edges: Vec<EdgeBinding>,
}

#[derive(Clone, Copy)]
struct EdgeBinding {
    id: i64,
    endpoints: [i64; 2],
    reverse: bool,
}

impl<'a> SourceLayoutBindings<'a> {
    /// Capture stable IDs before any stage creates temporary vessel records.
    pub(crate) fn new(authored: &'a Graph, translated: &LayoutGraph) -> Result<Self, Error> {
        if authored.nodes.len() != translated.nodes.len()
            || authored.edges.len() != translated.edges.len()
        {
            return Err(Error::InvalidGraph);
        }
        let mut node_ids = vec![0; authored.nodes.len()];
        for node in &translated.nodes {
            node_ids[node.input_index] = node.id;
        }
        let edges = translated
            .edges
            .iter()
            .map(|edge| EdgeBinding {
                id: edge.id,
                endpoints: [translated.nodes[edge.from].id, translated.nodes[edge.to].id],
                reverse: edge.reversed_for_layout,
            })
            .collect();
        Ok(Self {
            authored,
            node_ids,
            edges,
        })
    }

    /// Projects an already normalized source arena in the immutable authored order.
    pub(crate) fn project(
        &self,
        arena: &GraphArena,
        view: ViewId,
        consumed_sequence_edges: &HashSet<i64>,
        cancellation: Cancellation<'_>,
    ) -> Result<SourceLayout, Error> {
        self.project_layout(arena, view, consumed_sequence_edges, true, cancellation)
    }

    /// Builds an authored layout patch. Unreferenced positioned nodes and
    /// unreferenced result edge IDs may survive earlier graph transformations.
    pub(crate) fn project_authored_patch(
        &self,
        arena: &GraphArena,
        view: ViewId,
        consumed_sequence_edges: &HashSet<i64>,
        cancellation: Cancellation<'_>,
    ) -> Result<(SourceLayout, Vec<bool>), Error> {
        let layout =
            self.project_layout(arena, view, consumed_sequence_edges, false, cancellation)?;
        let retained = self
            .edges
            .iter()
            .map(|edge| !consumed_sequence_edges.contains(&edge.id))
            .collect();
        Ok((layout, retained))
    }

    fn project_layout(
        &self,
        arena: &GraphArena,
        view: ViewId,
        consumed_sequence_edges: &HashSet<i64>,
        strict: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<SourceLayout, Error> {
        let graph = arena.view(view);
        let mut result_nodes = HashMap::with_capacity(graph.nodes.len());
        for &slot in &graph.nodes {
            check(cancellation)?;
            let node = &arena.ordered_graph.nodes[slot];
            if arena.node_state[slot].top_left.is_none()
                || result_nodes.insert(node.id, slot).is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }
        if strict && result_nodes.len() != self.node_ids.len() {
            return Err(Error::InvalidGraph);
        }
        let mut nodes = Vec::with_capacity(self.node_ids.len());
        for (id, authored) in self.node_ids.iter().zip(&self.authored.nodes) {
            check(cancellation)?;
            let slot = *result_nodes.get(id).ok_or(Error::InvalidGraph)?;
            nodes.push(project_node(arena, slot, &authored.id, cancellation)?);
        }

        let mut result_edges = HashMap::with_capacity(graph.edges.len());
        for &slot in &graph.edges {
            check(cancellation)?;
            let edge = &arena.ordered_graph.edges[slot];
            if result_edges.insert(edge.id, slot).is_some() {
                return Err(Error::InvalidGraph);
            }
        }
        let mut edges = Vec::with_capacity(result_edges.len());
        for (binding, authored) in self.edges.iter().zip(&self.authored.edges) {
            check(cancellation)?;
            if consumed_sequence_edges.contains(&binding.id) {
                result_edges.remove(&binding.id);
                continue;
            }
            let slot = result_edges
                .remove(&binding.id)
                .ok_or(Error::InvalidGraph)?;
            let edge = &arena.ordered_graph.edges[slot];
            let endpoints = [
                arena.ordered_graph.nodes[edge.from].id,
                arena.ordered_graph.nodes[edge.to].id,
            ];
            if strict && endpoints != binding.endpoints {
                return Err(Error::InvalidGraph);
            }
            edges.push(project_edge(
                arena,
                slot,
                &authored.id,
                binding.reverse,
                strict,
                cancellation,
            )?);
        }
        if strict && !result_edges.is_empty() {
            return Err(Error::InvalidGraph);
        }

        Ok(SourceLayout { nodes, edges })
    }
}

fn project_node(
    arena: &GraphArena,
    slot: usize,
    id: &str,
    cancellation: Cancellation<'_>,
) -> Result<SourceNodeGeometry, Error> {
    check(cancellation)?;
    let node = &arena.ordered_graph.nodes[slot];
    let state = &arena.node_state[slot];
    let Point { x, y } = state.top_left.ok_or(Error::InvalidGraph)?;
    if !coordinate(x)
        || !coordinate(y)
        || !dimension(node.width)
        || !dimension(node.height)
        || node.width == 0.0
        || node.height == 0.0
        || !(x + node.width).is_finite()
        || !(y + node.height).is_finite()
    {
        return Err(Error::InvalidGraph);
    }
    let caption = node
        .label
        .as_ref()
        .map(|label| {
            Ok(SourceNodeCaption {
                position: arena.label_position(slot).unwrap_or_default(),
                size: caption_size(label.width, label.height)?,
            })
        })
        .transpose()?;
    Ok(SourceNodeGeometry {
        geometry: NodeGeometry {
            id: id.to_owned(),
            x,
            y,
            width: node.width,
            height: node.height,
        },
        caption,
        icon_position: arena.icon_position(slot),
        font_size: state.font_size,
    })
}

fn project_edge(
    arena: &GraphArena,
    slot: usize,
    id: &str,
    reverse: bool,
    project_renderer_center: bool,
    cancellation: Cancellation<'_>,
) -> Result<SourceEdgeGeometry, Error> {
    let edge = &arena.ordered_graph.edges[slot];
    let route = arena.edge_routes.get(&slot).ok_or(Error::InvalidGraph)?;
    if route.len() < 2 {
        return Err(Error::InvalidGraph);
    }
    for (index, point) in route.iter().enumerate() {
        if index % 256 == 0 {
            check(cancellation)?;
        }
        if !coordinate(point.x) || !coordinate(point.y) {
            return Err(Error::InvalidGraph);
        }
    }

    let endpoint_labels = arena
        .edge_endpoint_labels
        .get(&slot)
        .copied()
        .unwrap_or_default();
    let label_state = arena.edge_labels.get(&slot).copied().unwrap_or_default();
    if !(0.0..=1.0).contains(&label_state.percentage) {
        return Err(Error::InvalidGraph);
    }
    for [width, height] in endpoint_labels.size.into_iter().flatten() {
        caption_size(width, height)?;
    }

    let caption = edge
        .label
        .as_ref()
        .map(|label| {
            let anchor = label_state.anchor.ok_or(Error::InvalidGraph)?;
            Ok(SourceEdgeCaption {
                anchor: if reverse { anchor.mirrored() } else { anchor },
                percentage: if reverse {
                    1.0 - label_state.percentage
                } else {
                    label_state.percentage
                },
                size: caption_size(label.width, label.height)?,
            })
        })
        .transpose()?;

    let mut points = Vec::with_capacity(route.len());
    for index in 0..route.len() {
        if index % 256 == 0 {
            check(cancellation)?;
        }
        let point = route[if reverse {
            route.len() - 1 - index
        } else {
            index
        }];
        if edge.is_curve || points.last() != Some(&point) {
            points.push(point);
        }
    }
    if points.len() < 2 {
        return Err(Error::InvalidGraph);
    }

    let label = caption
        .as_ref()
        .filter(|_| project_renderer_center)
        .map(|caption| {
            let [width, height] = caption.size.map(f64::from);
            let stroke = endpoint_labels
                .stroke_width
                .map_or(RENDER_STROKE_WIDTH, f64::from);
            let route_label = RoutedLabel {
                anchor: caption.anchor,
                percentage: caption.percentage,
                width,
                height,
            };
            let top_left = route_label
                .source_top_left(&points, stroke)
                .ok_or(Error::InvalidGraph)?;
            Ok(Point {
                x: top_left.x + width / 2.0,
                y: top_left.y + height / 2.0,
            })
        })
        .transpose()?;

    Ok(SourceEdgeGeometry {
        geometry: EdgeGeometry {
            id: id.to_owned(),
            points,
            label,
        },
        caption,
        is_curve: edge.is_curve,
    })
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn coordinate(value: f64) -> bool {
    value.abs() <= MAX_RESULT_COORDINATE
}

fn dimension(value: f64) -> bool {
    (0.0..=MAX_RESULT_COORDINATE).contains(&value)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn caption_size(width: f64, height: f64) -> Result<[u32; 2], Error> {
    if !dimension(width) || !dimension(height) {
        return Err(Error::InvalidGraph);
    }
    Ok([width as u32, height as u32])
}

#[cfg(test)]
mod tests;
