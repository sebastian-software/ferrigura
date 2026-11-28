// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/layoutgraph/{node,graph}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::layout_graph::{LayoutGraph, LayoutNode, Shape};
use crate::{Error, NodeGeometry, Point, valid_dimension};

const CONTAINER_PADDING: f64 = 60.0;
const LABEL_PADDING: f64 = 5.0;

#[derive(Deserialize)]
pub struct PlacedContainer {
    pub id: i64,
    pub nodes: Vec<PlacedBody>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct PlacedBody {
    pub id: i64,
    pub position: Point,
    pub width: f64,
    pub height: f64,
}

/// Measured footprint of a container after its children have been placed.
#[derive(Deserialize, Serialize)]
pub struct FittedContainer {
    pub id: i64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy)]
struct Bounds {
    min: Point,
    max: Point,
}

impl Bounds {
    fn of<'a>(bodies: impl IntoIterator<Item = &'a PlacedBody>) -> Self {
        let mut min = Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        };
        let mut max = Point {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        };
        for body in bodies {
            min.x = min.x.min(body.position.x);
            min.y = min.y.min(body.position.y);
            max.x = max.x.max((body.position.x + body.width).round());
            max.y = max.y.max((body.position.y + body.height).round());
        }
        Self { min, max }
    }

    fn size(self) -> [f64; 2] {
        [self.max.x - self.min.x, self.max.y - self.min.y]
    }
}

/// The default rectangular container caption occupies the inside top center.
pub(in crate::layout_graph) fn padding(
    container: &LayoutNode,
    [width, height]: [f64; 2],
) -> [f64; 4] {
    let [mut horizontal, mut top, mut bottom] = [CONTAINER_PADDING; 3];
    if let Some(label) = &container.label {
        let label_width = label.width + 2.0 * LABEL_PADDING;
        let label_height = label.height + 2.0 * LABEL_PADDING;
        top = top.max(label_height);
        horizontal = horizontal.max(((label_width + 2.0 * horizontal - width) / 2.0).ceil());
        let extra_y = ((label_height + top + bottom - height) / 2.0).ceil();
        top = top.max(extra_y);
        bottom = bottom.max(extra_y);
    }
    [horizontal, top, horizontal, bottom]
}

/// Rewraps the frame around its current direct children without moving the children.
pub(in crate::layout_graph) fn wrap(
    graph: &LayoutGraph,
    index: usize,
    bodies: &mut [NodeGeometry],
) {
    let container = &graph.nodes[index];
    let frame = &bodies[index];
    let padding = padding(container, [frame.width, frame.height]);
    let bounds = live_child_bounds(graph, index, bodies);
    let [inside_x, inside_y] = inside_origin(frame.x, frame.y, padding);
    let [width, height] = fitted_dimensions(container, bounds.size(), padding);
    let frame = &mut bodies[index];
    frame.x += bounds.min.x - inside_x;
    frame.y += bounds.min.y - inside_y;
    frame.width = width;
    frame.height = height;
}

pub(in crate::layout_graph) fn child_fit_shift(
    graph: &LayoutGraph,
    index: usize,
    bodies: &[NodeGeometry],
) -> Point {
    let frame = &bodies[index];
    let bounds = live_child_bounds(graph, index, bodies);
    let [x, y] = inside_origin(
        frame.x,
        frame.y,
        padding(&graph.nodes[index], [frame.width, frame.height]),
    );
    Point {
        x: x - bounds.min.x,
        y: y - bounds.min.y,
    }
}

fn live_child_bounds(graph: &LayoutGraph, index: usize, bodies: &[NodeGeometry]) -> Bounds {
    let container = &graph.nodes[index];
    let children = container
        .children
        .iter()
        .map(|&slot| {
            let child = &bodies[slot];
            PlacedBody {
                id: graph.nodes[slot].id,
                position: Point {
                    x: child.x,
                    y: child.y,
                },
                width: child.width,
                height: child.height,
            }
        })
        .collect::<Vec<_>>();
    let mut bounds = Bounds::of(&children);
    for (&slot, child) in container.children.iter().zip(&children) {
        expand_caption(&mut bounds, &graph.nodes[slot], child);
    }
    if let Some(origin) = container.children.iter().find_map(|&slot| {
        let body = &bodies[slot];
        graph.nodes[slot].fixed_top_left.map(|fixed| Point {
            x: body.x - fixed.x,
            y: body.y - fixed.y,
        })
    }) {
        bounds.min = origin;
    }
    bounds
}

pub(in crate::layout_graph) fn inside_origin(
    x: f64,
    y: f64,
    [left, top, right, bottom]: [f64; 4],
) -> [f64; 2] {
    let [half_x, half_y] = [(left + right) / 2.0, (top + bottom) / 2.0];
    [
        (x + half_x).round() - (half_x.round() - left),
        (y + half_y).round() - (half_y.round() - top),
    ]
}

fn expand_caption(bounds: &mut Bounds, child: &LayoutNode, body: &PlacedBody) {
    if let Some(label) = &child.label
        && label.width > body.width
        && (body.position.x == bounds.min.x || body.position.x + body.width == bounds.max.x)
    {
        let inset = body.width / 2.0 - label.width / 2.0;
        bounds.min.x = bounds.min.x.min((body.position.x + inset).floor());
        bounds.max.x = bounds
            .max
            .x
            .max((body.position.x + body.width - inset).ceil());
    }
}

/// Translates a fitted frame's local bodies into its newly positioned rectangle.
pub(super) fn position_children(
    graph: &LayoutGraph,
    node_slots: &HashMap<i64, usize>,
    frame: &PlacedBody,
    bodies: &mut [PlacedBody],
) -> Result<(), Error> {
    let &index = node_slots.get(&frame.id).ok_or(Error::InvalidGraph)?;
    let container = &graph.nodes[index];
    let mut by_slot = HashMap::new();
    for body in &*bodies {
        let &slot = node_slots.get(&body.id).ok_or(Error::InvalidGraph)?;
        if by_slot.insert(slot, body).is_some() {
            return Err(Error::InvalidGraph);
        }
    }
    let children = container
        .children
        .iter()
        .map(|slot| by_slot.get(slot).copied())
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::InvalidGraph)?;
    if children.is_empty() || !frame.position.x.is_finite() || !frame.position.y.is_finite() {
        return Err(Error::InvalidGraph);
    }
    let mut bounds = Bounds::of(children.iter().copied());
    for (&slot, child) in container.children.iter().zip(children) {
        expand_caption(&mut bounds, &graph.nodes[slot], child);
    }
    let [inside_x, inside_y] = inside_origin(
        frame.position.x,
        frame.position.y,
        padding(container, [frame.width, frame.height]),
    );
    let dx = inside_x - bounds.min.x;
    let dy = inside_y - bounds.min.y;
    for body in bodies {
        body.position.x += dx;
        body.position.y += dy;
    }
    Ok(())
}

pub(in crate::layout_graph) fn fit_all(
    graph: &LayoutGraph,
    placed: &[PlacedContainer],
) -> Result<Vec<FittedContainer>, Error> {
    if graph
        .nodes
        .iter()
        .any(|node| !node.children.is_empty() && node.shape != Shape::Square)
        || graph.edges.iter().any(|edge| edge.from == edge.to)
    {
        return Err(Error::UnsupportedGraph);
    }
    let node_slots: HashMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let mut seen = HashSet::new();
    placed
        .iter()
        .map(|scope| {
            let index = *node_slots.get(&scope.id).ok_or(Error::InvalidGraph)?;
            if !seen.insert(index) {
                return Err(Error::InvalidGraph);
            }
            fit(graph, &node_slots, index, &scope.nodes)
        })
        .collect()
}

pub(super) fn fit(
    graph: &LayoutGraph,
    node_slots: &HashMap<i64, usize>,
    index: usize,
    bodies: &[PlacedBody],
) -> Result<FittedContainer, Error> {
    let container = &graph.nodes[index];
    if container.children.is_empty() || bodies.len() < container.children.len() {
        return Err(Error::InvalidGraph);
    }
    let mut by_node = HashMap::with_capacity(bodies.len());
    for body in bodies {
        let slot = *node_slots.get(&body.id).ok_or(Error::InvalidGraph)?;
        let mut parent = graph.nodes[slot].parent;
        while let Some(ancestor) = parent {
            if ancestor == index {
                break;
            }
            parent = graph.nodes[ancestor].parent;
        }
        if parent != Some(index)
            || !body.position.x.is_finite()
            || !body.position.y.is_finite()
            || !valid_dimension(body.width)
            || !valid_dimension(body.height)
            || by_node.insert(slot, body).is_some()
        {
            return Err(Error::InvalidGraph);
        }
    }
    let mut bounds = Bounds::of(bodies);
    for child in &container.children {
        let body = by_node.get(child).ok_or(Error::InvalidGraph)?;
        expand_caption(&mut bounds, &graph.nodes[*child], body);
    }
    let [width, height] = fitted_dimensions(
        container,
        bounds.size(),
        padding(container, [container.width, container.height]),
    );
    Ok(FittedContainer {
        id: container.id,
        width,
        height,
    })
}

fn fitted_dimensions(
    container: &LayoutNode,
    [mut width, mut height]: [f64; 2],
    [left, top, right, bottom]: [f64; 4],
) -> [f64; 2] {
    let [pad_x, pad_y] = [left + right, top + bottom];
    if let Some(label) = &container.label {
        if container.desired_width.is_none() {
            width = width.max(label.width - pad_x + 4.0 * LABEL_PADDING);
        }
        if container.desired_height.is_none() {
            height = height.max(label.height - pad_y + 4.0 * LABEL_PADDING);
        }
    }
    [
        (width + pad_x)
            .ceil()
            .max(container.desired_width.unwrap_or(0.0)),
        (height + pad_y)
            .ceil()
            .max(container.desired_height.unwrap_or(0.0)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Graph;

    #[test]
    fn rectangular_fitting_reserves_the_title_and_overhanging_child_caption() {
        let measured: Graph = serde_json::from_value(serde_json::json!({
            "nodes": [
                {"id":"frame","isGroup":true,"shape":"rect","width":0,"height":0,"label":"Title","labelWidth":120,"labelHeight":90},
                {"id":"child","parentId":"frame","isGroup":false,"shape":"rect","width":40,"height":30,"label":"Caption","labelWidth":90,"labelHeight":20}
            ],
            "edges":[]
        }))
        .unwrap();
        let graph = LayoutGraph::translate(&measured).unwrap();
        let placed = PlacedContainer {
            id: graph.nodes[0].id,
            nodes: vec![PlacedBody {
                id: graph.nodes[1].id,
                position: Point { x: 20.0, y: 10.0 },
                width: 40.0,
                height: 30.0,
            }],
        };
        let fitted = fit_all(&graph, &[placed]).unwrap();
        assert_eq!((fitted[0].width, fitted[0].height), (220.0, 215.0));
    }
}
