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

use crate::normalize::normalize_routed;
use crate::ovg_seed::PortShape;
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
    let mut routes = Vec::with_capacity(ordered.len());
    for (index, arrows, label) in ordered {
        let slot = port_owners
            .iter()
            .position(|assigned| *assigned == Some(arrows))
            .or_else(|| port_owners.iter().position(Option::is_none))
            .expect("there are four rectangle corners for the four arrowhead combinations");
        let points = corner_route(node, corners[slot], offsets[slot]);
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
pub(crate) fn rectangle_loop_extents(body: &NodeGeometry, edges: &[&Edge]) -> LoopExtents {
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
    for (index, points) in
        rectangle_loops_in_routing_order(&origin, edges.iter().copied(), layout_arrowheads)
    {
        for point in points {
            minimum.x = minimum.x.min(point.x);
            minimum.y = minimum.y.min(point.y);
            maximum.x = maximum.x.max(point.x);
            maximum.y = maximum.y.max(point.y);
        }
        if let Some(label) = rectangle_loop_label(edges[index])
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

pub(crate) fn loops_by_host(graph: &Graph) -> HashMap<&str, Vec<&Edge>> {
    let mut loops = HashMap::<_, Vec<_>>::new();
    for edge in graph.edges.iter().filter(|edge| edge.source == edge.target) {
        loops.entry(edge.source.as_str()).or_default().push(edge);
    }
    loops
}

pub(crate) fn single_loops(graph: &Graph) -> Result<HashMap<&str, &Edge>, Error> {
    let mut loops = HashMap::new();
    for edge in graph.edges.iter().filter(|edge| edge.source == edge.target) {
        if loops.insert(edge.source.as_str(), edge).is_some() {
            return Err(Error::UnsupportedGraph);
        }
    }
    Ok(loops)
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
