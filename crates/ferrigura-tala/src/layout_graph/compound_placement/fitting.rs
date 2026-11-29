// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/layoutgraph/{node,graph}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::label_geometry::CaptionPosition;
use crate::layout_graph::bounds::{BoundsNode, fixed_bounding_box_values};
use crate::layout_graph::geometry::LoopExtents;
use crate::layout_graph::{LayoutGraph, LayoutNode, Shape, geometry::finite_positioned_box};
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
    if let Some(label) = &container.label
        && !container
            .packing_decoration
            .label_position
            .is_some_and(CaptionPosition::outside)
    {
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
    let children = &graph.nodes[index].children;
    let body_at = |slot: usize| {
        let body = bodies.get(slot)?;
        Some((
            Point {
                x: body.x,
                y: body.y,
            },
            [body.width, body.height],
        ))
    };
    fitted_bounds(graph, index, children, body_at)
        .expect("placed containers carry valid ownership and geometry")
}

fn fitted_bounds(
    graph: &LayoutGraph,
    index: usize,
    measured: &[usize],
    body_at: impl Fn(usize) -> Option<(Point, [f64; 2])>,
) -> Result<Bounds, Error> {
    let (min, max) = fixed_bounding_box_values(measured, |slot| {
        let source = graph.nodes.get(slot)?;
        let (position, size) = body_at(slot)
            .map_or((None, [source.width, source.height]), |(position, size)| {
                (Some(position), size)
            });
        BoundsNode::from_layout(graph, slot, position, size, LoopExtents::default())
    })
    .map_err(|error| error.into_layout_error())?;
    let mut bounds = Bounds { min, max };
    let container = &graph.nodes[index];
    let automatic_room = needs_automatic_caption_room(graph, container, &body_at);
    for &slot in &container.children {
        let (position, [width, _]) = body_at(slot).ok_or(Error::InvalidGraph)?;
        expand_caption(
            &mut bounds,
            &graph.nodes[slot],
            position,
            width,
            automatic_room,
        );
    }
    Ok(bounds)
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

fn needs_automatic_caption_room(
    graph: &LayoutGraph,
    container: &LayoutNode,
    body_at: &impl Fn(usize) -> Option<(Point, [f64; 2])>,
) -> bool {
    if container.shape != Shape::Square
        || container.fixed_top_left.is_some()
        || container.desired_width.is_some()
        || container.desired_height.is_some()
    {
        return false;
    }
    container
        .children
        .iter()
        .filter(|&&slot| {
            let child = &graph.nodes[slot];
            let decoration = child.packing_decoration;
            decoration.icon_position.is_some()
                && decoration.icon_position_fixed
                && !decoration.label_position_fixed
                && child
                    .label
                    .as_ref()
                    .zip(body_at(slot))
                    .is_some_and(|(label, (_, [width, _]))| label.width > width)
        })
        .take(2)
        .count()
        == 1
}

fn expand_caption(
    bounds: &mut Bounds,
    child: &LayoutNode,
    position: Point,
    width: f64,
    automatic_room: bool,
) {
    let decoration = child.packing_decoration;
    let fixed_outside = decoration.label_position_fixed
        && decoration
            .label_position
            .is_some_and(CaptionPosition::outside);
    if let Some(label) = &child.label
        && label.width > width
        && (automatic_room || !fixed_outside)
        && (position.x == bounds.min.x || position.x + width == bounds.max.x)
    {
        let inset = width / 2.0 - label.width / 2.0;
        bounds.min.x = bounds.min.x.min((position.x + inset).floor());
        bounds.max.x = bounds.max.x.max((position.x + width - inset).ceil());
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
    let by_slot = scoped_bodies(graph, node_slots, index, bodies)?;
    let children = &container.children;
    if children.is_empty()
        || !finite_positioned_box(Some(frame.position), frame.width, frame.height)
    {
        return Err(Error::InvalidGraph);
    }
    let bounds = fitted_bounds(graph, index, children, |slot| {
        by_slot
            .get(&slot)
            .map(|body| (body.position, [body.width, body.height]))
    })?;
    let [inside_x, inside_y] = inside_origin(
        frame.position.x,
        frame.position.y,
        padding(container, [frame.width, frame.height]),
    );
    let dx = inside_x - bounds.min.x;
    let dy = inside_y - bounds.min.y;
    if bodies.iter().any(|body| {
        !finite_positioned_box(
            Some(Point {
                x: body.position.x + dx,
                y: body.position.y + dy,
            }),
            body.width,
            body.height,
        )
    }) {
        return Err(Error::InvalidGraph);
    }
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
    if container.children.is_empty()
        || bodies.len() < container.children.len()
        || bodies
            .iter()
            .any(|body| !valid_dimension(body.width) || !valid_dimension(body.height))
    {
        return Err(Error::InvalidGraph);
    }
    let by_node = scoped_bodies(graph, node_slots, index, bodies)?;
    let measured = bodies
        .iter()
        .map(|body| node_slots[&body.id])
        .collect::<Vec<_>>();
    let bounds = fitted_bounds(graph, index, &measured, |slot| {
        by_node
            .get(&slot)
            .map(|body| (body.position, [body.width, body.height]))
    })?;
    let [width, height] = fitted_dimensions(
        container,
        bounds.size(),
        padding(container, [container.width, container.height]),
    );
    if !width.is_finite() || !height.is_finite() {
        return Err(Error::InvalidGraph);
    }
    Ok(FittedContainer {
        id: container.id,
        width,
        height,
    })
}

fn scoped_bodies<'a>(
    graph: &LayoutGraph,
    node_slots: &HashMap<i64, usize>,
    owner: usize,
    bodies: &'a [PlacedBody],
) -> Result<HashMap<usize, &'a PlacedBody>, Error> {
    let mut by_node = HashMap::with_capacity(bodies.len());
    for body in bodies {
        let slot = *node_slots.get(&body.id).ok_or(Error::InvalidGraph)?;
        if slot == owner
            || !graph.guarded_descendant_of(slot, owner, |_| Ok(()))?
            || !finite_positioned_box(Some(body.position), body.width, body.height)
            || by_node.insert(slot, body).is_some()
        {
            return Err(Error::InvalidGraph);
        }
    }
    Ok(by_node)
}

fn fitted_dimensions(
    container: &LayoutNode,
    [mut width, mut height]: [f64; 2],
    [left, top, right, bottom]: [f64; 4],
) -> [f64; 2] {
    let [pad_x, pad_y] = [left + right, top + bottom];
    if let Some(label) = &container.label
        && !container
            .packing_decoration
            .label_position
            .is_some_and(CaptionPosition::outside)
    {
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

#[cfg(test)]
mod scoped_tests;
