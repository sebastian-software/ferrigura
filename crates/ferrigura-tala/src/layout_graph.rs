// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Ordered solver input translated from Ferrigura's measured flowchart graph.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

pub use crate::geometry::HerdSide;
use crate::label_geometry::CaptionPosition;
use crate::limits::MAX_TOPOLOGY_DEPTH;
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Graph, Node, NodeGeometry, Point};

pub(crate) const MAX_NODES: usize = 10_000;
pub(crate) const MAX_EDGES: usize = 50_000;
const MAX_MEASUREMENT: f64 = 1_000_000.0;
const FIRST_SPILL_ID: i64 = 1 << 32;
const LABEL_PADDING: f64 = 5.0;

mod ancestry;
mod arrangement;
pub(crate) mod bounds;
pub use arrangement::{Arrangement, RoutingCluster};
pub(crate) mod body_movement;
mod compound_placement;
pub(crate) use compound_placement::orientation::OrientationTrial;
mod edge_appearance;
pub use edge_appearance::Appearance;
pub(crate) mod geometry;
pub(crate) mod route_jitter;
pub(crate) mod route_port;
pub(crate) mod scoring_hash;
pub(crate) use compound_placement::routing::CompoundRoutingOrder;
pub use compound_placement::{FittedContainer, PlacedBody, PlacedContainer};
pub use geometry::crossings::count_segment_crossings;
pub(crate) mod cluster_workspace;
pub(crate) mod hierarchy_preprocess;
pub(crate) mod leaf_clusters;
pub(crate) mod ordinary_placement;
pub(crate) mod ordinary_trees;
pub use ordinary_placement::checkpoint as ordinary_placement_checkpoint;
pub use ordinary_placement::first_candidates_checkpoint as cluster_sized_candidates_checkpoint;
pub use ordinary_placement::sized_phase_checkpoint as cluster_sized_phase_checkpoint;
pub use ordinary_placement::tree_routing_checkpoint as ordinary_tree_routing_checkpoint;
mod prescale;
mod projected_geometry;
pub use projected_geometry::{
    SourceEdgeCaption, SourceEdgeGeometry, SourceNodeCaption, SourceNodeGeometry,
};
mod reachability;
mod scope_order;
mod scratch;
mod sequence_geometry;
pub use sequence_geometry::{SequenceGeometry, StepBody, sequence_advance};
mod step_paint;
pub use step_paint::StepPaint;
// Built in isolation until the source pipeline owns this view.
#[allow(
    dead_code,
    unused_imports,
    reason = "The source pipeline is integrated stage by stage"
)]
pub(crate) mod source_views;
mod topology;
pub(crate) use ancestry::Ownership;
pub(crate) use reachability::OwnerViews;
pub(crate) use topology::{
    AuthoredEdge, AuthoredEdgeError, AuthoredObjectConstraints, AuthoredObjectError,
    AuthoredObjectUpdate, AuthoredPaintState, AuthoredRouteUpdate, object_lookup_key,
    paint_alpha_bounds,
};
pub use topology::{AuthoredObjectState, AuthoredRouteDestination, AuthoredRouteState};
#[doc(hidden)]
pub mod source_clusters;
#[doc(hidden)]
pub mod source_hierarchy;
#[doc(hidden)]
pub mod source_sequences;
#[doc(hidden)]
pub mod source_trees;
pub(crate) mod tree_preprocess;
pub use cluster_workspace::Capture as ClusterPlacementCapture;
pub use ordinary_trees::proof::{
    CoreCapture as TreeCoreCapture, PlacedCapture as TreePlacementCapture,
    checkpoint as tree_placement_checkpoint,
};
#[cfg(test)]
pub(crate) use prescale::port_dimensions;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) enum Direction {
    Top,
    Right,
    Bottom,
    Left,
}

impl Direction {
    fn parse(value: Option<&str>) -> Result<Option<Self>, Error> {
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return Ok(None);
        };
        let direction = match value.to_ascii_uppercase().as_str() {
            "TB" | "TD" => Self::Bottom,
            "BT" => Self::Top,
            "LR" => Self::Right,
            "RL" => Self::Left,
            _ => return Err(Error::InvalidGraph),
        };
        Ok(Some(direction))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) enum Shape {
    Square,
    Diamond,
    Circle,
    Oval,
    Cylinder,
    Hexagon,
    Table,
}

impl From<Shape> for crate::node_shape::PortShape {
    fn from(shape: Shape) -> Self {
        match shape {
            Shape::Square => Self::Square,
            Shape::Diamond => Self::Diamond,
            Shape::Circle => Self::Circle,
            Shape::Oval => Self::Oval,
            Shape::Cylinder => Self::Cylinder,
            Shape::Hexagon => Self::Hexagon,
            Shape::Table => Self::Table(0),
        }
    }
}

impl From<crate::node_shape::D2ShapeKind> for Shape {
    fn from(kind: crate::node_shape::D2ShapeKind) -> Self {
        use crate::node_shape::D2ShapeKind;

        match kind {
            D2ShapeKind::Diamond => Self::Diamond,
            D2ShapeKind::Circle => Self::Circle,
            D2ShapeKind::Oval => Self::Oval,
            D2ShapeKind::Cylinder => Self::Cylinder,
            D2ShapeKind::Hexagon => Self::Hexagon,
            D2ShapeKind::Table => Self::Table,
            _ => Self::Square,
        }
    }
}

impl Shape {
    pub(crate) fn parse(node: &Node) -> Result<Self, Error> {
        if node.is_group {
            return Ok(Self::Square);
        }
        use crate::node_shape::D2ShapeKind;
        let canonical = match node.shape.as_str() {
            "" | "rect" | "rectangle" | "square" | "squareRect" | "rounded" | "round-rect"
            | "roundedRect" => "Square",
            "diam" | "diamond" | "question" => "Diamond",
            "circle" | "circ" => "Circle",
            "stadium" | "oval" | "pill" => "Oval",
            "cylinder" | "cyl" | "db" => "Cylinder",
            "hexagon" | "hex" => "Hexagon",
            "sql_table" | "Table" => "Table",
            _ => return Err(Error::UnsupportedGraph),
        };
        match D2ShapeKind::from_type_name(canonical) {
            Some(D2ShapeKind::Square) => Ok(Self::Square),
            Some(D2ShapeKind::Diamond) => Ok(Self::Diamond),
            Some(D2ShapeKind::Circle) => Ok(Self::Circle),
            Some(D2ShapeKind::Oval) => Ok(Self::Oval),
            Some(D2ShapeKind::Cylinder) => Ok(Self::Cylinder),
            Some(D2ShapeKind::Hexagon) => Ok(Self::Hexagon),
            Some(D2ShapeKind::Table) => Ok(Self::Table),
            _ => Err(Error::UnsupportedGraph),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Label {
    pub text: String,
    pub width: f64,
    pub height: f64,
}

impl Label {
    fn measured(text: &str, width: f64, height: f64) -> Option<Self> {
        (!text.is_empty()).then(|| Self {
            text: text.to_owned(),
            width: width.ceil(),
            height: height.ceil(),
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LayoutNode {
    pub id: i64,
    pub input_index: usize,
    pub absolute_id: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub incident_edges: Vec<usize>,
    pub direction: Option<Direction>,
    pub shape: Shape,
    pub width: f64,
    pub height: f64,
    pub label: Option<Label>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_top_left: Option<Point>,
    #[serde(default, skip_serializing_if = "PackingDecoration::is_empty")]
    pub packing_decoration: PackingDecoration,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PackingDecoration {
    pub label_position: Option<CaptionPosition>,
    pub label_position_fixed: bool,
    pub icon_position: Option<CaptionPosition>,
    pub icon_position_fixed: bool,
    pub is_3d: bool,
    pub is_multiple: bool,
}

impl PackingDecoration {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl LayoutNode {
    pub(crate) fn fixed_origin(&self, positioned: Point) -> Option<Point> {
        self.fixed_top_left.map(|fixed| Point {
            x: positioned.x - fixed.x,
            y: positioned.y - fixed.y,
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LayoutEdge {
    pub id: i64,
    pub absolute_id: String,
    pub from: usize,
    pub to: usize,
    pub source_arrow: bool,
    pub target_arrow: bool,
    pub reversed_for_layout: bool,
    pub min_width: f64,
    pub min_height: f64,
    pub label: Option<Label>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_curve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_radius: Option<String>,
}

impl LayoutEdge {
    pub(crate) fn adjacent(&self, node: usize) -> usize {
        if node == self.from {
            self.to
        } else {
            self.from
        }
    }
}

/// An owned graph. Nodes use D2 depth-first order and edges keep input order.
/// Each seed can own a clone of this state.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct LayoutGraph {
    pub direction: Option<Direction>,
    pub roots: Vec<usize>,
    pub nodes: Vec<LayoutNode>,
    pub edges: Vec<LayoutEdge>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Component {
    pub nodes: Vec<usize>,
    pub edges: Vec<usize>,
}

impl LayoutGraph {
    pub(crate) fn order_for_layout(
        &self,
        input: &Graph,
        layout: &crate::Layout,
    ) -> Result<(Vec<usize>, Vec<usize>), Error> {
        let node_slots: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(slot, node)| (input.nodes[node.input_index].id.as_str(), slot))
            .collect();
        let edge_slots: HashMap<_, _> = input
            .edges
            .iter()
            .enumerate()
            .map(|(slot, edge)| (edge.id.as_str(), slot))
            .collect();
        let nodes = layout
            .nodes
            .iter()
            .map(|node| {
                node_slots
                    .get(node.id.as_str())
                    .copied()
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let edges = layout
            .edges
            .iter()
            .map(|edge| {
                edge_slots
                    .get(edge.id.as_str())
                    .copied()
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((nodes, edges))
    }

    pub(crate) fn reordered(&self, nodes: &[usize], edges: &[usize]) -> Result<Self, Error> {
        topology::validate_solver_objects(self)?;
        let node_slots = inverse_order(nodes, self.nodes.len())?;
        let edge_slots = inverse_order(edges, self.edges.len())?;
        let mut result = Self {
            direction: self.direction,
            roots: self.roots.iter().map(|&node| node_slots[node]).collect(),
            nodes: nodes.iter().map(|&node| self.nodes[node].clone()).collect(),
            edges: edges.iter().map(|&edge| self.edges[edge].clone()).collect(),
        };
        for node in &mut result.nodes {
            node.parent = node.parent.map(|parent| node_slots[parent]);
            for child in &mut node.children {
                *child = node_slots[*child];
            }
            for edge in &mut node.incident_edges {
                *edge = edge_slots[*edge];
            }
        }
        for edge in &mut result.edges {
            edge.from = node_slots[edge.from];
            edge.to = node_slots[edge.to];
        }
        Ok(result)
    }

    pub(crate) fn guarded_descendant_of(
        &self,
        node: usize,
        ancestor: usize,
        step: impl FnMut(Option<usize>) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        ancestry::guarded_descendant_of(
            Some(node),
            Some(ancestor),
            |index| ancestry::Ownership::contained(self.nodes[index].parent),
            step,
        )
    }

    /// Reserves space for measured shapes and the port demand of incident edges.
    pub(crate) fn prescale(&mut self) {
        prescale::apply(self);
    }

    /// Splits ordinary flat topology using Go's breadth-first incident order
    /// for nodes and the original graph order for edges.
    pub(crate) fn flat_components(&self) -> Vec<Component> {
        reachability::split(
            0..self.nodes.len(),
            self.edges
                .iter()
                .enumerate()
                .map(|(index, edge)| (index, edge.from, edge.to)),
            |node| reachability::incident_neighbors(self, node),
        )
        .into_iter()
        .map(|group| Component {
            nodes: group.nodes,
            edges: group.edges,
        })
        .collect()
    }

    /// Translates the measured graph into the state supplied to each seed.
    ///
    /// # Errors
    /// Rejects malformed measurements and topology, unsupported measured shapes,
    /// or input beyond the source engine's bounds.
    pub(crate) fn translate(graph: &Graph) -> Result<Self, Error> {
        Self::translate_with_cancellation(graph, Cancellation::None)
    }

    pub(crate) fn translate_with_cancellation(
        graph: &Graph,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let guard = WorkGuard::new(cancellation, "TranslateGraph", i64::MAX)
            .map_err(WorkError::into_layout_error)?;
        if graph.nodes.len() > MAX_NODES || graph.edges.len() > MAX_EDGES {
            return Err(Error::WorkLimit);
        }
        let direction = Direction::parse(graph.direction.as_deref())?;
        let check = || guard.check().map_err(WorkError::into_layout_error);
        let topology = topology::Topology::new(graph, check)?;
        let mut nodes = Vec::<LayoutNode>::with_capacity(graph.nodes.len());
        let mut paths = Vec::<Vec<&str>>::with_capacity(graph.nodes.len());
        let mut slots = vec![0; graph.nodes.len()];
        let mut roots = Vec::new();

        for input_index in topology.preorder {
            check()?;
            let node = &graph.nodes[input_index];
            let slot = nodes.len();
            slots[input_index] = slot;
            let parent = topology.parents[input_index].map(|index| slots[index]);
            let mut path = parent.map_or_else(Vec::new, |index| paths[index].clone());
            path.push(&topology.object_keys[input_index]);
            let absolute_id = path.join(".");
            paths.push(path);
            if let Some(parent) = parent {
                nodes[parent].children.push(slot);
            } else {
                roots.push(slot);
            }
            let width = group_side(node.is_group, node.width, node.label_width);
            let height = group_side(node.is_group, node.height, node.label_height);
            nodes.push(LayoutNode {
                id: 0,
                input_index,
                absolute_id,
                parent,
                children: Vec::new(),
                incident_edges: Vec::new(),
                direction: Direction::parse(node.direction.as_deref())?,
                shape: Shape::parse(node)?,
                width,
                height,
                label: Label::measured(&node.label, node.label_width, node.label_height),
                desired_width: None,
                desired_height: None,
                fixed_top_left: None,
                packing_decoration: PackingDecoration::default(),
            });
        }
        let ids = allocate_ids(nodes.iter().map(|node| node.absolute_id.as_bytes()), check)?;
        for (node, id) in nodes.iter_mut().zip(ids) {
            node.id = id;
        }

        let mut edge_ids = HashSet::with_capacity(graph.edges.len());
        let mut edges = Vec::with_capacity(graph.edges.len());
        for (index, edge) in graph.edges.iter().enumerate() {
            check()?;
            if edge.id.is_empty()
                || !edge_ids.insert(edge.id.as_str())
                || !valid_measurement(edge.label_width)
                || !valid_measurement(edge.label_height)
            {
                return Err(Error::InvalidGraph);
            }
            let source = slots[*topology
                .indices
                .get(edge.source.as_str())
                .ok_or(Error::InvalidGraph)?];
            let target = slots[*topology
                .indices
                .get(edge.target.as_str())
                .ok_or(Error::InvalidGraph)?];
            let absolute_id = edge_key(
                &paths[source],
                &paths[target],
                edge.source_arrow,
                edge.target_arrow,
                index,
            );
            let reversed_for_layout = edge.source_arrow && !edge.target_arrow;
            let (from, to, source_arrow, target_arrow) = if reversed_for_layout {
                (target, source, false, true)
            } else {
                (source, target, edge.source_arrow, edge.target_arrow)
            };
            nodes[from].incident_edges.push(index);
            if from != to {
                nodes[to].incident_edges.push(index);
            }
            edges.push(LayoutEdge {
                id: 0,
                absolute_id,
                from,
                to,
                source_arrow,
                target_arrow,
                reversed_for_layout,
                min_width: edge.label_width.ceil() + 2.0 * LABEL_PADDING,
                min_height: edge.label_height.ceil() + 2.0 * LABEL_PADDING,
                label: Label::measured(&edge.label, edge.label_width, edge.label_height),
                is_curve: false,
                border_radius: None,
            });
        }
        let ids = allocate_ids(edges.iter().map(|edge| edge.absolute_id.as_bytes()), check)?;
        for (edge, id) in edges.iter_mut().zip(ids) {
            edge.id = id;
        }
        Ok(Self {
            direction,
            roots,
            nodes,
            edges,
        })
    }
}

/// Captures the translated graph or its first placement stage for parity replay.
///
/// # Errors
/// Returns the same errors as measured input translation.
pub fn checkpoint(graph: &Graph, prescale: bool) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    if prescale {
        graph.prescale();
    }
    Ok(graph)
}

/// Captures hierarchy candidates and projected scopes from measured workspace
/// topology before any sequence or tree rewrite.
///
/// # Errors
/// Returns the same errors as measured input translation.
pub fn hierarchy_preprocess_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let graph = LayoutGraph::translate(graph)?;
    Ok(graph.hierarchy_preprocess())
}

/// Captures active placement order and the detached trees after preprocessing.
/// # Errors
/// Returns measured translation, graph invariant or work-limit errors.
pub fn tree_preprocess_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    #[derive(Serialize)]
    struct Checkpoint {
        tree: tree_preprocess::Capture,
        hierarchy: hierarchy_preprocess::HierarchyPreprocess,
    }

    let graph = LayoutGraph::translate(graph)?;
    let trees = graph.tree_preprocess()?;
    Ok(Checkpoint {
        tree: trees.capture(&graph),
        hierarchy: graph.hierarchy_for(&trees),
    })
}

/// Captures the initialized flat cluster workspace in solver order.
/// # Errors
/// Returns measured translation, tree preprocessing, or clustering failures.
pub fn cluster_workspace_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<ClusterPlacementCapture, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let mut random = crate::go_rand::GoRand::new(seed);
    let workspace =
        cluster_workspace::ClusterWorkspace::collapse(&graph, &trees, &[], seed, &mut random)?;
    Ok(workspace.capture(&graph))
}

/// Replays placed leaf cluster cleanup using the supplied placement stage.
/// # Errors
/// Rejects invalid graph identities or inconsistent measured workspaces.
pub fn cluster_cleanup_checkpoint(
    graph: &Graph,
    seed: i64,
    placed: ClusterPlacementCapture,
) -> Result<ClusterPlacementCapture, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let mut random = crate::go_rand::GoRand::new(seed);
    let mut workspace =
        cluster_workspace::ClusterWorkspace::collapse(&graph, &trees, &[], seed, &mut random)?;
    workspace.apply_placement_capture(&graph, placed)?;
    workspace.expand()?;
    Ok(workspace.capture(&graph))
}

/// Captures measured leaf cluster admission and endpoint rebinding.
/// # Errors
/// Returns measured translation, tree preprocessing, or work-limit errors.
pub fn leaf_cluster_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let state = graph.leaf_clusters(&trees, &[])?;
    Ok(state.capture(&graph))
}

/// Captures recursive child order and shared-uncle proximity hints for rectangular scopes.
///
/// # Errors
/// Rejects invalid measurements and scopes requiring tree, cluster, or hierarchy placement.
pub fn compound_placement_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    compound_placement::checkpoint(&graph, None)
}

/// Replays compound placement through assignment of child proximity hints,
/// passing the footprint of each already fitted scope into its siblings.
/// # Errors
/// Rejects invalid scoped measurements or unsupported compound topology.
pub fn compound_herd_checkpoint(
    graph: &Graph,
    fitted: &[FittedContainer],
) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    compound_placement::checkpoint(&graph, Some(fitted))
}

/// Fits automatic rectangular frames to the combined bodies in each local scope.
///
/// # Errors
/// Rejects unsupported shapes, loop reserves, and invalid scoped bodies.
pub fn compound_fitting_checkpoint(
    graph: &Graph,
    placed: &[PlacedContainer],
) -> Result<Vec<FittedContainer>, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    compound_placement::fitting::fit_all(&graph, placed)
}

/// Solves leaf scopes from measured input through local packing and frame fitting.
/// # Errors
/// Rejects topology outside ordinary rectangular compound placement or exhausted work.
pub fn compound_leaf_layout_checkpoint(
    graph: &Graph,
    seed: i64,
    positioned_frames: &[PlacedBody],
) -> Result<impl Serialize, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    compound_placement::leaf::place_all(graph, &translated, seed, positioned_frames)
}

/// Places rectangular nested scopes from measured input before global refinement.
///
/// # Errors
/// Rejects unsupported shapes, other grouping phases, or exhausted placement work.
pub fn compound_node_placement_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    Ok(compound_placement::workspace::place_all(
        graph,
        &translated,
        seed,
        &mut OrientationTrial::default(),
    )?
    .scopes)
}

/// Captures the installed clusters and active bodies after compound placement.
///
/// # Errors
/// Rejects unsupported grouping and invalid or exhausted placement work.
pub fn grouped_compound_placement_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let topology = translated.tree_preprocess()?;
    let (_, grouped) = compound_placement::workspace::place_grouped(
        &translated,
        &topology,
        seed,
        &mut OrientationTrial::default(),
    )?;
    Ok(grouped.capture(&translated))
}

pub(crate) fn wrap_compound_frame(graph: &LayoutGraph, frame: usize, nodes: &mut [NodeGeometry]) {
    compound_placement::fitting::wrap(graph, frame, nodes);
}

pub(crate) fn compound_frame_padding(
    graph: &LayoutGraph,
    index: usize,
    body: &NodeGeometry,
) -> [f64; 4] {
    compound_placement::fitting::padding(&graph.nodes[index], [body.width, body.height])
}

pub(crate) fn compound_frame_inside(
    graph: &LayoutGraph,
    index: usize,
    body: &NodeGeometry,
) -> crate::Point {
    let padding = compound_frame_padding(graph, index, body);
    let [x, y] = compound_placement::fitting::inside_origin(body.x, body.y, padding);
    crate::Point { x, y }
}

pub(crate) fn compound_child_fit_shift(
    graph: &LayoutGraph,
    frame: usize,
    nodes: &[NodeGeometry],
) -> crate::Point {
    compound_placement::fitting::child_fit_shift(graph, frame, nodes)
}

/// Records native routing order using canonical node and edge slots.
///
/// # Errors
/// Rejects compound topology that requires an unported grouping stage.
pub fn compound_routing_order_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    CompoundRoutingOrder::new(&graph)
}

/// Records the routing inventory of a fully refined grouped compound seed.
///
/// # Errors
/// Rejects unsupported grouping and invalid or exhausted placement work.
#[doc(hidden)]
pub fn grouped_compound_routing_order_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let (mut grouped, _) =
        refine_grouped_compound(&graph, seed, false, &mut OrientationTrial::default())?;
    let topology = graph.tree_preprocess()?;
    CompoundRoutingOrder::restored_grouped(&graph, topology, &mut grouped)
}

/// Returns positioned rectangular compound bodies at the routing boundary,
/// in D2 authored traversal order.
///
/// # Errors
/// Rejects unsupported compound grouping or packing, invalid input, or exhausted work.
pub fn compound_routing_bodies(graph: &Graph, seed: i64) -> Result<Vec<NodeGeometry>, Error> {
    compound_routing_bodies_for_trial(graph, seed, &mut OrientationTrial::default())
}

pub(crate) fn compound_routing_bodies_for_trial(
    graph: &Graph,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<Vec<NodeGeometry>, Error> {
    Ok(refined_compound(graph, seed, false, orientation)?.0)
}

/// Records the optional source-orientation attempt up to the routing boundary.
///
/// # Errors
/// Rejects unsupported compound grouping or packing, invalid input, or exhausted work.
pub fn compound_source_trial_checkpoint(
    graph: &Graph,
    seed: i64,
    turn_horizontal_sources: bool,
) -> Result<impl Serialize, Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SourceTrial {
        eligible: bool,
        nodes: Vec<NodeGeometry>,
    }
    let mut orientation = OrientationTrial {
        turn_horizontal_sources,
        ..OrientationTrial::default()
    };
    let nodes = compound_routing_bodies_for_trial(graph, seed, &mut orientation)?;
    Ok(SourceTrial {
        eligible: orientation.source_eligible,
        nodes,
    })
}

/// Records the global stages after recursively placing authored scopes.
///
/// # Errors
/// Rejects unsupported compound grouping or packing, invalid input, or exhausted work.
pub fn compound_refinement_checkpoint(graph: &Graph, seed: i64) -> Result<impl Serialize, Error> {
    refined_compound(graph, seed, true, &mut OrientationTrial::default())?
        .1
        .ok_or(Error::InvalidGraph)
}

fn refined_compound(
    graph: &Graph,
    seed: i64,
    trace: bool,
    orientation: &mut OrientationTrial,
) -> Result<
    (
        Vec<NodeGeometry>,
        Option<crate::sizeless::CompoundSwapCheckpoint>,
    ),
    Error,
> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let placed = compound_placement::workspace::place_all(graph, &translated, seed, orientation)?;
    let root = placed.scopes.last().ok_or(Error::InvalidGraph)?;
    let bodies: HashMap<_, _> = root.nodes.iter().map(|node| (node.id, node)).collect();
    let nodes = translated
        .nodes
        .iter()
        .map(|node| {
            let body = bodies.get(&node.id).ok_or(Error::InvalidGraph)?;
            Ok(NodeGeometry {
                id: graph.nodes[node.input_index].id.clone(),
                x: body.position.x,
                y: body.position.y,
                width: body.width,
                height: body.height,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    crate::sizeless::refine_compound(
        graph,
        &translated,
        &nodes,
        crate::sizeless::CompoundProximity {
            nears: placed.nears,
            herd_fences: placed.herd_fences,
        },
        crate::sizeless::CompoundGroups::default(),
        trace,
        orientation,
    )
}

/// Records the placed and restored geometry of one grouped compound seed.
///
/// # Errors
/// Rejects unsupported grouping and invalid or exhausted placement work.
pub fn grouped_compound_refinement_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Capture {
        refinement: crate::sizeless::CompoundSwapCheckpoint,
        cleanup: ClusterPlacementCapture,
        routing_ready: ClusterPlacementCapture,
    }
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let (mut grouped, refinement) =
        refine_grouped_compound(&translated, seed, true, &mut OrientationTrial::default())?;
    grouped.expand()?;
    let cleanup = grouped.capture(&translated);
    pad_grouped_compound(&mut grouped)?;
    Ok(Capture {
        refinement: refinement.ok_or(Error::InvalidGraph)?,
        cleanup,
        routing_ready: grouped.capture(&translated),
    })
}

fn refine_grouped_compound(
    graph: &LayoutGraph,
    seed: i64,
    trace: bool,
    orientation: &mut OrientationTrial,
) -> Result<
    (
        cluster_workspace::ClusterWorkspace,
        Option<crate::sizeless::CompoundSwapCheckpoint>,
    ),
    Error,
> {
    use crate::sizeless::{CompoundGroups, CompoundProximity};
    use ordinary_placement::{
        Projection, apply_cluster_refinements, apply_positions, cluster_links, cluster_refinements,
        positions,
    };

    let topology = graph.tree_preprocess()?;
    let (placed, mut grouped) =
        compound_placement::workspace::place_grouped(graph, &topology, seed, orientation)?;
    let active = grouped.project_layout(graph)?;
    let projection = Projection::new(graph, &grouped)?;
    let bodies = positions(&grouped)?;
    let vessels: Vec<_> = grouped
        .nodes
        .iter()
        .map(|node| matches!(node, leaf_clusters::Endpoint::Vessel(_)))
        .collect();
    let mut geometry = cluster_refinements(&grouped)?;
    let mut links = cluster_links(&grouped)?;
    let (bodies, refinement) = crate::sizeless::refine_compound(
        &projection.graph,
        &active,
        &bodies,
        CompoundProximity {
            nears: placed.nears,
            herd_fences: placed.herd_fences,
        },
        CompoundGroups {
            vessels: &vessels,
            geometry: &mut geometry,
            links: &mut links,
        },
        trace,
        orientation,
    )?;
    apply_positions(&mut grouped, &bodies)?;
    apply_cluster_refinements(&mut grouped, geometry)?;
    Ok((grouped, refinement))
}

pub(crate) struct GroupedRoutingGeometry {
    pub nodes: Vec<NodeGeometry>,
    pub clusters: Vec<RoutingCluster>,
    pub order: CompoundRoutingOrder,
}

pub(crate) fn grouped_compound_routing_geometry(
    input: &Graph,
    translated: &LayoutGraph,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<GroupedRoutingGeometry, Error> {
    let (mut grouped, _) = refine_grouped_compound(translated, seed, false, orientation)?;
    let topology = translated.tree_preprocess()?;
    let order = CompoundRoutingOrder::restored_grouped(translated, topology, &mut grouped)?;
    pad_grouped_compound(&mut grouped)?;
    let nodes = grouped
        .authored
        .iter()
        .zip(&translated.nodes)
        .map(|(node, authored)| {
            let point = node.position.ok_or(Error::InvalidGraph)?;
            Ok(NodeGeometry {
                id: input.nodes[authored.input_index].id.clone(),
                x: point.x,
                y: point.y,
                width: node.width,
                height: node.height,
            })
        })
        .collect::<Result<_, _>>()?;
    grouped.clusters.sort_by_key(|cluster| cluster.vessel.id);
    let clusters = grouped
        .clusters
        .into_iter()
        .map(|cluster| RoutingCluster {
            members: cluster.members,
            arrangement: cluster.arrangement,
            desired: cluster.desired_arrangement,
        })
        .collect();
    Ok(GroupedRoutingGeometry {
        nodes,
        clusters,
        order,
    })
}

fn pad_grouped_compound(workspace: &mut cluster_workspace::ClusterWorkspace) -> Result<(), Error> {
    for node in workspace.nodes.clone() {
        let point = workspace
            .node_mut(node)
            .position
            .as_mut()
            .ok_or(Error::InvalidGraph)?;
        point.x += 1_000.0;
        point.y += 1_000.0;
    }
    Ok(())
}

fn inverse_order(order: &[usize], size: usize) -> Result<Vec<usize>, Error> {
    if order.len() != size {
        return Err(Error::InvalidGraph);
    }
    let mut inverse = vec![usize::MAX; size];
    for (index, &original) in order.iter().enumerate() {
        let mapped = inverse.get_mut(original).ok_or(Error::InvalidGraph)?;
        if std::mem::replace(mapped, index) != usize::MAX {
            return Err(Error::InvalidGraph);
        }
    }
    Ok(inverse)
}

fn valid_measurement(value: f64) -> bool {
    (0.0..=MAX_MEASUREMENT).contains(&value)
}

fn group_side(is_group: bool, size: f64, label_size: f64) -> f64 {
    if is_group {
        size.max(label_size.ceil()).max(1.0)
    } else {
        size
    }
}

fn object_key(id: &str) -> String {
    let mut key = String::with_capacity(1 + id.len() * 2);
    key.push('n');
    for byte in id.bytes() {
        write!(key, "{byte:02x}").expect("writing to a string cannot fail");
    }
    key
}

fn edge_key(
    source: &[&str],
    target: &[&str],
    source_arrow: bool,
    target_arrow: bool,
    index: impl std::fmt::Display,
) -> String {
    let prefix = source
        .iter()
        .take(source.len().min(target.len()) - 1)
        .zip(target)
        .take_while(|(source, target)| source == target)
        .count();
    let arrow = match (source_arrow, target_arrow) {
        (false, false) => "--",
        (true, false) => "<-",
        (false, true) => "->",
        (true, true) => "<->",
    };
    let mut key = String::new();
    for component in &source[..prefix] {
        key.push_str(component);
        key.push('.');
    }
    write!(
        key,
        "({} {arrow} {})[{index}]",
        source[prefix..].join("."),
        target[prefix..].join(".")
    )
    .expect("writing to a string cannot fail");
    key
}

fn fnv32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2_166_136_261, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

fn allocate_ids<'a>(
    keys: impl IntoIterator<Item = &'a [u8]>,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<Vec<i64>, Error> {
    const CHECK_STRIDE: usize = 256;
    let mut seen = HashSet::new();
    let mut buckets = HashMap::new();
    let mut hashed = Vec::new();
    for (index, key) in keys.into_iter().enumerate() {
        if index.is_multiple_of(CHECK_STRIDE) {
            check()?;
        }
        if !seen.insert(key) {
            return Err(Error::InvalidGraph);
        }
        let hash = fnv32(key);
        *buckets.entry(hash).or_insert(0) += 1;
        hashed.push((hash, key));
    }
    let mut ids = vec![0; hashed.len()];
    let mut spills = Vec::new();
    for (index, (hash, key)) in hashed.into_iter().enumerate() {
        if index.is_multiple_of(CHECK_STRIDE) {
            check()?;
        }
        if hash != 0 && buckets[&hash] == 1 {
            ids[index] = i64::from(hash);
        } else {
            spills.push((hash, key, index));
        }
    }
    spills.sort_unstable();
    check()?;
    for (id, (_, _, index)) in (FIRST_SPILL_ID..).zip(spills) {
        ids[index] = id;
    }
    Ok(ids)
}

#[cfg(test)]
mod tests;
