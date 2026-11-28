// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde:
// d2layouts/d2talalayout/internal/loops/loops.go (corner routing for rectangular loops),
// internal/nodeshape/snappoints.go (squareSnapPoints), internal/layoutgraph/node.go
// (ports), internal/placement/stages.go (Prescale, Pad, Normalize), and patch.go
// (buildEdgePatch). Label and route arithmetic come from D2's lib/label/label.go
// (GetPointOnRoute, chopPrecision) and lib/geo/route.go (GetPointAtDistance).

use std::collections::HashMap;

use crate::layout_graph::LayoutGraph;
use crate::normalize::normalize_routed;
use crate::ovg_seed::{PortShape, PortSide};
use crate::quality::loop_inspection::{LoopEdge, LoopInspection, LoopNode, inspect_loop_clearance};
use crate::quality::{PositionedEdge, PositionedGraph, PositionedNode};
use crate::route_output::{Anchor, LAYOUT_STROKE_WIDTH, RoutedEdge, RoutedLabel};
use crate::{Edge, EdgeGeometry, Error, Graph, NodeGeometry, Point};

mod shaped_loops;
pub(crate) use shaped_loops::isolated_shaped_loop;

const SHARED_PORT_LOOP_GAP: f64 = 30.0;
pub(super) const SIDE_EDGE_SPACING: f64 = 40.0;
const PLACEMENT_PADDING: f64 = 1000.0;

/// Lays out one unpinned rectangle and its only edge, a self-loop.
///
/// The first loop takes the first free corner pair (left, then top). The
/// nearest of the rectangle's three snap points on each side is its quarter
/// port. The result uses the authored traversal and the D2 connection's
/// final label center after normalization.
pub(crate) fn isolated_rectangle_loop(
    node: &mut NodeGeometry,
    edge: &Edge,
) -> Result<EdgeGeometry, Error> {
    prepare(node);
    let mut route = positioned_rectangle_loop(node, edge);
    normalize_routed(std::slice::from_mut(node), std::slice::from_mut(&mut route))?;
    route.into_geometry()
}

/// Routes the first loop on a rectangle whose position and size are already resolved.
pub(crate) fn positioned_rectangle_loop(node: &NodeGeometry, edge: &Edge) -> RoutedEdge {
    let points = first_positioned_rectangle_loop(node);
    routed_loop(edge, points, rectangle_loop_label(edge))
}

pub fn first_positioned_rectangle_loop(node: &NodeGeometry) -> [Point; 5] {
    corner_route(node, Corner::TopLeft, [0.0, 0.0])
}

pub(crate) fn rectangle_loop_label(edge: &Edge) -> Option<RoutedLabel> {
    (!edge.label.is_empty()).then(|| RoutedLabel {
        anchor: Anchor::OutsideTopCenter,
        percentage: 0.5,
        width: edge.label_width.ceil(),
        height: edge.label_height.ceil(),
    })
}

/// Lays out the unpinned rectangle when all its edges are unlabeled self-loops.
///
/// The Go adapter normalizes source-only arrows before layout, so there are
/// three arrowhead classes: one arrow, both arrows, and no arrows. With equal
/// label areas, the upstream stable ordering preserves edge order inside
/// each class. Classes take corners in that order and grow their routes
/// independently.
pub(crate) fn isolated_unlabeled_loops(
    node: &mut NodeGeometry,
    edges: &[Edge],
) -> Result<Vec<EdgeGeometry>, Error> {
    prepare(node);
    let mut planned = rectangle_loops_in_routing_order(node, edges.iter(), layout_arrowheads);
    if planned.len() != edges.len() {
        return Err(Error::InvalidGraph);
    }
    planned.sort_unstable_by_key(|(index, _)| *index);
    let mut routes: Vec<_> = planned
        .into_iter()
        .map(|(index, points)| routed_loop(&edges[index], points, None))
        .collect();
    normalize_routed(std::slice::from_mut(node), &mut routes)?;
    routes.into_iter().map(RoutedEdge::into_geometry).collect()
}

/// Routes and conditionally repairs the selected isolated rectangle's loops.
pub(crate) fn isolated_rectangle_loops(
    node: &mut NodeGeometry,
    authored: &[Edge],
    graph: &LayoutGraph,
) -> Result<Vec<EdgeGeometry>, Error> {
    let planned = |split| {
        let mut body = node.clone();
        prepare(&mut body);
        let mut routes = corner_loops_in_routing_order(
            &body,
            authored.iter(),
            layout_arrowheads,
            PortShape::Square,
            split,
        );
        if routes.len() != authored.len() {
            return Err(Error::InvalidGraph);
        }
        routes.sort_unstable_by_key(|(index, _)| *index);
        let mut routes = routes
            .into_iter()
            .map(|(index, points)| {
                let edge = &authored[index];
                routed_loop(edge, points, rectangle_loop_label(edge))
            })
            .collect::<Vec<_>>();
        normalize_routed(std::slice::from_mut(&mut body), &mut routes)?;
        Ok((body, routes))
    };
    let (body, routes) = planned(false)?;
    if let Ok(before) = inspect_isolated_loops(&body, graph, &routes)
        && before.conflicts() > 0
        && let Ok((candidate_body, candidate_routes)) = planned(true)
        && let Ok(after) = inspect_isolated_loops(&candidate_body, graph, &candidate_routes)
        && after.improves(&before)
        && let Ok(candidate) = candidate_routes
            .into_iter()
            .map(RoutedEdge::into_geometry)
            .collect()
    {
        *node = candidate_body;
        return Ok(candidate);
    }
    let complete = routes
        .into_iter()
        .map(RoutedEdge::into_geometry)
        .collect::<Result<_, _>>()?;
    *node = body;
    Ok(complete)
}

fn inspect_isolated_loops(
    node: &NodeGeometry,
    graph: &LayoutGraph,
    routes: &[RoutedEdge],
) -> Result<LoopInspection, Error> {
    let body = crate::flat::body_box(node);
    let bodies = [body];
    let paths: Vec<_> = routes.iter().map(|route| route.points.clone()).collect();
    let edge_labels: Vec<_> = graph.edges.iter().map(|edge| edge.label.as_ref()).collect();
    let fixed: Vec<_> = routes.iter().map(|route| route.label).collect();
    let captions = crate::labeling::place_shaped_ordinary(
        &bodies,
        &[PortShape::Square],
        &[graph.nodes[0].label.as_ref()],
        &paths,
        &edge_labels,
        &fixed,
    )?;
    let positioned = PositionedGraph {
        nodes: vec![PositionedNode {
            body,
            container: None,
            effective_container: None,
            ancestry_parent: None,
            is_container: false,
            clustered: false,
            label: captions.node_boxes[0],
            outside_label: captions.node_label_outside[0],
            icon: None,
            outside_icon_reserve: None,
            fixed_top_left: None,
            modifier_extension: None,
            loop_offsets: [0.0; 4],
        }],
        edges: paths
            .into_iter()
            .zip(captions.edge_boxes)
            .map(|(points, label)| PositionedEdge {
                source: 0,
                target: 0,
                points,
                label,
                label_is_positioned: label.is_some(),
                source_arrowhead_label: None,
                target_arrowhead_label: None,
            })
            .collect(),
        detached_ancestry: Vec::new(),
    };
    let metadata: Vec<_> = graph
        .edges
        .iter()
        .map(|edge| LoopEdge {
            id: edge.id,
            invisible: false,
            curved: edge.is_curve,
        })
        .collect();
    inspect_loop_clearance(
        &positioned,
        &[LoopNode {
            id: graph.nodes[0].id,
            rectangular: true,
            invisible: false,
            has_loop_offsets: true,
        }],
        &metadata,
        None,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn layout_arrowheads(edge: &Edge) -> [bool; 2] {
    [
        edge.source_arrow && edge.target_arrow,
        edge.source_arrow || edge.target_arrow,
    ]
}

fn rectangle_loops_in_routing_order<'a>(
    node: &NodeGeometry,
    edges: impl IntoIterator<Item = &'a Edge>,
    arrowheads: impl Fn(&Edge) -> [bool; 2],
) -> Vec<(usize, [Point; 5])> {
    corner_loops_in_routing_order(node, edges, arrowheads, PortShape::Square, false)
}

fn corner_loops_in_routing_order<'a>(
    node: &NodeGeometry,
    edges: impl IntoIterator<Item = &'a Edge>,
    arrowheads: impl Fn(&Edge) -> [bool; 2],
    shape: PortShape,
    split: bool,
) -> Vec<(usize, [Point; 5])> {
    let rank = |[source, target]: [bool; 2]| match (source, target) {
        (true, false) | (false, true) => 0,
        (true, true) => 1,
        (false, false) => 2,
    };
    let mut ordered: Vec<_> = edges
        .into_iter()
        .enumerate()
        .filter(|(_, edge)| edge.source == edge.target)
        .map(|(index, edge)| (index, arrowheads(edge), rectangle_loop_label(edge)))
        .collect();
    ordered.sort_by(|&(_, first, first_label), &(_, second, second_label)| {
        if first != second {
            return rank(first).cmp(&rank(second));
        }
        let area =
            |label: Option<RoutedLabel>| label.map_or(0.0, |label| label.width * label.height);
        area(first_label)
            .partial_cmp(&area(second_label))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let corners = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];
    let mut port_owners = [None; 4];
    let mut offsets = [[0.0, 0.0]; 4];
    let split = split && ordered.len() > 1 && ordered.windows(2).all(|pair| pair[0].1 == pair[1].1);
    let mut routes = Vec::with_capacity(ordered.len());
    for (ordinal, (index, arrows, label)) in ordered.into_iter().enumerate() {
        let slot = if split {
            [0, 3, 1, 2][ordinal % 4]
        } else {
            port_owners
                .iter()
                .position(|assigned| *assigned == Some(arrows))
                .or_else(|| port_owners.iter().position(Option::is_none))
                .expect("there are four rectangle corners for the four arrowhead combinations")
        };
        let corner = corners[slot];
        let points = if shape == PortShape::Square {
            corner_route(node, corner, offsets[slot])
        } else {
            shaped_loops::corner_shape_loop(node, shape, corner.sides(), offsets[slot])
        };
        let [from, from_bend, _, to_bend, to] = points;
        let [label_width, label_height] =
            label.map_or([0.0, 0.0], |label| [label.width, label.height]);
        offsets[slot] = [
            (from.x - from_bend.x).abs() + (to.x - to_bend.x).abs() + label_width,
            (from.y - from_bend.y).abs() + (to.y - to_bend.y).abs() + label_height,
        ];
        port_owners[slot] = Some(arrows);
        routes.push((index, points));
    }
    routes
}

fn prepare(node: &mut NodeGeometry) {
    // Prescale counts zero adjacent nodes when all edges are loops, so the
    // minimum side is one SideEdgeSpacing. placeNodes starts this node at 0,0
    // and Pad runs before routing. The padded origin affects label rounding.
    node.width = node.width.max(SIDE_EDGE_SPACING);
    node.height = node.height.max(SIDE_EDGE_SPACING);
    node.x = PLACEMENT_PADDING;
    node.y = PLACEMENT_PADDING;
}

#[derive(Clone, Copy)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    const fn sides(self) -> [PortSide; 2] {
        match self {
            Self::TopLeft => [PortSide::Left, PortSide::Top],
            Self::TopRight => [PortSide::Top, PortSide::Right],
            Self::BottomLeft => [PortSide::Bottom, PortSide::Left],
            Self::BottomRight => [PortSide::Right, PortSide::Bottom],
        }
    }
}

fn corner_route(
    node: &NodeGeometry,
    corner: Corner,
    [horizontal, vertical]: [f64; 2],
) -> [Point; 5] {
    let quarter_x = node.x + (node.width * 0.25).round();
    let quarter_y = node.y + (node.height * 0.25).round();
    let (from, to, from_bend, to_bend, from_vertical) = match corner {
        Corner::TopLeft => (
            Point {
                x: node.x,
                y: quarter_y,
            },
            Point {
                x: quarter_x,
                y: node.y,
            },
            Point {
                x: node.x - horizontal - SHARED_PORT_LOOP_GAP,
                y: quarter_y,
            },
            Point {
                x: quarter_x,
                y: node.y - vertical - SHARED_PORT_LOOP_GAP,
            },
            false,
        ),
        Corner::TopRight => {
            let side_x = node.x + node.width.round();
            let port_x = node.x + (node.width * 0.75).round();
            (
                Point {
                    x: port_x,
                    y: node.y,
                },
                Point {
                    x: side_x,
                    y: quarter_y,
                },
                Point {
                    x: port_x,
                    y: node.y - vertical - SHARED_PORT_LOOP_GAP,
                },
                Point {
                    x: side_x + horizontal + SHARED_PORT_LOOP_GAP,
                    y: quarter_y,
                },
                true,
            )
        }
        Corner::BottomLeft => {
            let side_y = node.y + node.height.round();
            let port_y = node.y + (node.height * 0.75).round();
            (
                Point {
                    x: quarter_x,
                    y: side_y,
                },
                Point {
                    x: node.x,
                    y: port_y,
                },
                Point {
                    x: quarter_x,
                    y: side_y + vertical + SHARED_PORT_LOOP_GAP,
                },
                Point {
                    x: node.x - horizontal - SHARED_PORT_LOOP_GAP,
                    y: port_y,
                },
                true,
            )
        }
        Corner::BottomRight => {
            let side_x = node.x + node.width.round();
            let side_y = node.y + node.height.round();
            let port_x = node.x + (node.width * 0.75).round();
            let port_y = node.y + (node.height * 0.75).round();
            (
                Point {
                    x: side_x,
                    y: port_y,
                },
                Point {
                    x: port_x,
                    y: side_y,
                },
                Point {
                    x: side_x + horizontal + SHARED_PORT_LOOP_GAP,
                    y: port_y,
                },
                Point {
                    x: port_x,
                    y: side_y + vertical + SHARED_PORT_LOOP_GAP,
                },
                false,
            )
        }
    };
    let intersection = if from_vertical {
        Point {
            x: to_bend.x,
            y: from_bend.y,
        }
    } else {
        Point {
            x: from_bend.x,
            y: to_bend.y,
        }
    };
    [from, from_bend, intersection, to_bend, to]
}

fn routed_loop(edge: &Edge, points: [Point; 5], label: Option<RoutedLabel>) -> RoutedEdge {
    RoutedEdge {
        id: edge.id.clone(),
        points: points.to_vec(),
        label,
        reversed_for_layout: edge.source_arrow && !edge.target_arrow,
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct LoopExtents {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
}

impl LoopExtents {
    pub(crate) fn clearance(
        self,
        other_extents: Self,
        body: &NodeGeometry,
        point: Point,
        other: &NodeGeometry,
    ) -> f64 {
        let (self_x, other_x) = if point.x + body.width < other.x {
            (self.right, other_extents.left)
        } else if other.x + other.width < point.x {
            (self.left, other_extents.right)
        } else {
            (0.0, 0.0)
        };
        let (self_y, other_y) = if point.y + body.height < other.y {
            (self.bottom, other_extents.top)
        } else if other.y + other.height < point.y {
            (self.top, other_extents.bottom)
        } else {
            (0.0, 0.0)
        };
        self_x.max(self_y) + other_x.max(other_y)
    }
}

/// Measures loop routes and captions used by placement before any node moves.
fn loop_extents(
    body: &NodeGeometry,
    edges: &[(usize, &Edge)],
    shape: PortShape,
    separate: bool,
) -> LoopExtents {
    let origin = NodeGeometry {
        id: String::new(),
        x: 0.0,
        y: 0.0,
        width: body.width,
        height: body.height,
    };
    let mut minimum = Point { x: 0.0, y: 0.0 };
    let mut maximum = Point {
        x: body.width.round(),
        y: body.height.round(),
    };
    for (index, points) in corner_loops_in_routing_order(
        &origin,
        edges.iter().map(|&(_, edge)| edge),
        layout_arrowheads,
        shape,
        separate,
    ) {
        for point in points {
            minimum.x = minimum.x.min(point.x);
            minimum.y = minimum.y.min(point.y);
            maximum.x = maximum.x.max(point.x);
            maximum.y = maximum.y.max(point.y);
        }
        if let Some(label) = rectangle_loop_label(edges[index].1)
            && let Some(top_left) = label.top_left(&points, LAYOUT_STROKE_WIDTH)
        {
            minimum.x = minimum.x.min(top_left.x);
            minimum.y = minimum.y.min(top_left.y);
            maximum.x = maximum.x.max(top_left.x + label.width);
            maximum.y = maximum.y.max(top_left.y + label.height);
        }
    }
    LoopExtents {
        left: -minimum.x.round(),
        top: -minimum.y.round(),
        right: maximum.x.round() - body.width.round(),
        bottom: maximum.y.round() - body.height.round(),
    }
}

/// Loop growth relative to the source node bounds, rounded once for each route.
pub(crate) fn source_loop_offsets(
    body: &NodeGeometry,
    edges: &[Edge],
    shape: PortShape,
    separate: bool,
    [extension_x, extension_y]: [f64; 2],
) -> [f64; 4] {
    use crate::layout_graph::geometry::{go_max, go_min};

    let original = [
        body.x,
        body.y - extension_y,
        (body.x + body.width).round() + extension_x,
        (body.y + body.height).round(),
    ];
    let mut bounds = original;
    for (index, points) in
        corner_loops_in_routing_order(body, edges, layout_arrowheads, shape, separate)
    {
        let mut extent = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for point in points {
            extent[0] = go_min(extent[0], point.x);
            extent[1] = go_min(extent[1], point.y);
            extent[2] = go_max(extent[2], point.x);
            extent[3] = go_max(extent[3], point.y);
        }
        if let Some(label) = rectangle_loop_label(&edges[index])
            && let Some(top_left) = label.top_left(&points, LAYOUT_STROKE_WIDTH)
        {
            extent[0] = go_min(extent[0], top_left.x);
            extent[1] = go_min(extent[1], top_left.y);
            extent[2] = go_max(extent[2], top_left.x + label.width);
            extent[3] = go_max(extent[3], top_left.y + label.height);
        }
        bounds[0] = go_min(bounds[0], extent[0].round());
        bounds[1] = go_min(bounds[1], extent[1].round());
        bounds[2] = go_max(bounds[2], extent[2].round());
        bounds[3] = go_max(bounds[3], extent[3].round());
    }
    std::array::from_fn(|side| (bounds[side] - original[side]).abs().round())
}

pub(crate) struct AuthoredLoops<'a> {
    edges: Vec<(usize, &'a Edge)>,
    shape: PortShape,
}

impl AuthoredLoops<'_> {
    pub(crate) fn extents(&self, body: &NodeGeometry) -> LoopExtents {
        self.extents_with_corners(body, false)
    }

    pub(crate) fn extents_with_corners(&self, body: &NodeGeometry, separate: bool) -> LoopExtents {
        loop_extents(body, &self.edges, self.shape, separate)
    }

    pub(crate) fn routes(
        &self,
        body: &NodeGeometry,
        separate: bool,
    ) -> impl Iterator<Item = (usize, [Point; 5])> + '_ {
        corner_loops_in_routing_order(
            body,
            self.edges.iter().map(|&(_, edge)| edge),
            layout_arrowheads,
            self.shape,
            separate,
        )
        .into_iter()
        .map(|(local, points)| (self.edges[local].0, points))
    }

    pub(crate) fn can_separate_corners(&self) -> bool {
        self.edges.len() > 1
            && self
                .edges
                .windows(2)
                .all(|pair| layout_arrowheads(pair[0].1) == layout_arrowheads(pair[1].1))
    }

    pub(crate) fn is_multi(&self) -> bool {
        self.edges.len() > 1
    }
}

pub(crate) fn loops_by_host(graph: &Graph) -> HashMap<&str, AuthoredLoops<'_>> {
    let mut edges = graph
        .edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| edge.source == edge.target)
        .peekable();
    if edges.peek().is_none() {
        return HashMap::new();
    }
    let nodes: HashMap<_, _> = graph
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut loops = HashMap::<_, AuthoredLoops<'_>>::new();
    for (slot, edge) in edges {
        let owner = edge.source.as_str();
        let group = loops.entry(owner).or_insert_with(|| AuthoredLoops {
            edges: Vec::new(),
            shape: nodes
                .get(owner)
                .and_then(|node| crate::layout_graph::Shape::parse(node).ok())
                .map_or(PortShape::Square, PortShape::from),
        });
        group.edges.push((slot, edge));
    }
    loops
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        node: NodeGeometry,
        edge: Edge,
        expected_node: NodeGeometry,
        expected_edge: EdgeGeometry,
    }

    #[test]
    fn isolated_rectangles_match_pinned_go_layout() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("routing/rectangle-loops.json")).unwrap();
        assert_eq!(cases.len(), 9);
        for mut case in cases {
            let edge = isolated_rectangle_loop(&mut case.node, &case.edge).unwrap();
            assert_eq!(case.node, case.expected_node, "{}", case.name);
            assert_eq!(edge, case.expected_edge, "{}", case.name);
        }
    }

    #[derive(Deserialize)]
    struct LoopGroup {
        name: String,
        node: NodeGeometry,
        edges: Vec<Edge>,
        expected_node: NodeGeometry,
        expected_edges: Vec<EdgeGeometry>,
    }

    #[test]
    fn unlabeled_loop_groups_match_pinned_go_layout() {
        let cases: Vec<LoopGroup> =
            serde_json::from_str(include_str!("routing/rectangle-loop-groups.json")).unwrap();
        assert_eq!(cases.len(), 5);
        for mut case in cases {
            let edges = isolated_unlabeled_loops(&mut case.node, &case.edges).unwrap();
            assert_eq!(case.node, case.expected_node, "{}", case.name);
            assert_eq!(edges, case.expected_edges, "{}", case.name);
        }
    }
}

#[cfg(test)]
#[path = "routing/upstream_tests.rs"]
mod upstream_tests;
