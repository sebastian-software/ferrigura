//! Ported from ELK (Eclipse Layout Kernel), commit 9bc93474e, Copyright (c) Kiel University and others.
//! SPDX-License-Identifier: EPL-2.0
//! Source: plugins/org.eclipse.elk.graph/src/org/eclipse/elk/graph/ElkNode.java (and ElkPort, ElkLabel, ElkEdge, ElkShape)
//!
//! The ELK graph model, `org.eclipse.elk.graph` in the Java sources.
//!
//! The Java model is generated EMF; the port keeps the fields and the property
//! holders and drops the EMF machinery. [`ElkNode`] is the root or a child,
//! [`ElkPort`], [`ElkLabel`] and [`ElkEdge`] are its parts.

use crate::core::data::property::PropertyHolder;
use crate::core::math::KVector;

pub mod json_import;

/// A shape: position and size, as `ElkShape` has them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shape {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A node, or the root of a graph.
#[derive(Debug, Clone, Default)]
pub struct ElkNode {
    pub id: String,
    pub shape: Shape,
    pub properties: PropertyHolder,
    pub ports: Vec<ElkPort>,
    pub labels: Vec<ElkLabel>,
    pub children: Vec<ElkNode>,
    pub edges: Vec<ElkEdge>,
}

/// A port of a node.
#[derive(Debug, Clone, Default)]
pub struct ElkPort {
    pub id: String,
    pub shape: Shape,
    pub properties: PropertyHolder,
    pub labels: Vec<ElkLabel>,
}

/// A label.
#[derive(Debug, Clone, Default)]
pub struct ElkLabel {
    pub id: Option<String>,
    pub text: Option<String>,
    pub shape: Shape,
    pub properties: PropertyHolder,
}

/// An edge. Its endpoints are node ids; edges at ports are not supported yet.
#[derive(Debug, Clone, Default)]
pub struct ElkEdge {
    pub id: String,
    pub sources: Vec<String>,
    pub targets: Vec<String>,
    pub properties: PropertyHolder,
    pub labels: Vec<ElkLabel>,
    /// The route of the edge, as the layout sets it: `ElkEdge.getSections()`.
    pub sections: Vec<ElkEdgeSection>,
    /// `CoreOptions.JUNCTION_POINTS` as the layout sets it: where the edge meets the other edges of
    /// its hyperedge.
    pub junction_points: Option<Vec<KVector>>,
}

/// A section of an edge's route: its end points and the bend points between them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ElkEdgeSection {
    pub start: KVector,
    pub end: KVector,
    pub bend_points: Vec<KVector>,
}
