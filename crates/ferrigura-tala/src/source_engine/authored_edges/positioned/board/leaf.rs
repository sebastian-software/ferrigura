// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_continuity.go.

use std::collections::HashMap;

use super::{Board, BoardPatch, BoardRoutes, MAX_GRAPH_SIZE, OffsetBounds, check};
use crate::{Error, Point, layout_graph::Direction, limits::Cancellation};

pub(super) mod place;

/// The retained geometry path handles unchanged or removed leaves without
/// conducting a new placement search.
pub(super) fn continue_leaf(
    previous: &Board<'_>,
    current: &Board<'_>,
    cancellation: Cancellation<'_>,
) -> Result<Option<Option<BoardPatch>>, Error> {
    let (small, large) = if previous.nodes.len() <= current.nodes.len() {
        (previous, current)
    } else {
        (current, previous)
    };
    let added = large.nodes.len() - small.nodes.len();
    if added > 1
        || large.edges.len().checked_sub(small.edges.len()) != Some(added)
        || !previous.leaves_supported
        || !current.leaves_supported
    {
        return Ok(None);
    }
    let small_nodes: HashMap<_, _> = small
        .nodes
        .iter()
        .map(|node| (node.identity.as_str(), node))
        .collect();
    let small_edges: HashMap<_, _> = small
        .edges
        .iter()
        .map(|edge| (edge.identity.as_str(), edge))
        .collect();
    let mut leaf = None;
    for (slot, node) in large.nodes.iter().enumerate() {
        if let Some(other) = small_nodes.get(node.identity.as_str()) {
            if node.local != other.local
                || node.body[2..] != other.body[2..]
                || node.label != other.label
                || node.label_size != other.label_size
            {
                return Ok(None);
            }
        } else if added == 0 || leaf.replace(slot).is_some() {
            return Ok(None);
        }
    }
    let mut link = None;
    for edge in &large.edges {
        if !small_edges.contains_key(edge.identity.as_str()) {
            let [from, to] = edge.endpoints;
            if leaf.is_none()
                || from == to
                || ![from, to].contains(&leaf.expect("leaf was found"))
                || link.replace(edge).is_some()
            {
                return Ok(None);
            }
        }
    }
    if leaf.is_some() != link.is_some() {
        return Ok(None);
    }

    let old_nodes: HashMap<_, _> = previous
        .nodes
        .iter()
        .map(|node| (node.identity.as_str(), node))
        .collect();
    let old_edges: HashMap<_, _> = previous
        .edges
        .iter()
        .map(|edge| (edge.identity.as_str(), edge))
        .collect();
    let shift = translation(current, &old_nodes, &old_edges);
    let mut added_geometry = None;
    if std::ptr::eq(current, large)
        && shift.is_none()
        && let (Some(slot), Some(edge)) = (leaf, link)
    {
        let [from, to] = edge.endpoints;
        let leaf_is_source = from == slot;
        let host = if leaf_is_source { to } else { from };
        let before = old_nodes[current.nodes[host].identity.as_str()];
        let host_index = previous
            .nodes
            .iter()
            .position(|node| std::ptr::eq(node, before))
            .expect("matched host");
        let preferred = match edge.arrows {
            [true, false] => current.direction.map(opposite),
            [false, true] => current.direction,
            _ => None,
        };
        let [_, _, width, height] = current.nodes[slot].body;
        added_geometry = place::place(
            host_index,
            previous.nodes.iter().map(|node| node.body),
            previous.edges.iter().map(|edge| edge.path.as_slice()),
            [width, height],
            preferred,
            leaf_is_source,
            cancellation,
        );
        if added_geometry.is_none() {
            check(cancellation)?;
            return Ok(None);
        }
    }
    check(cancellation)?;
    if let Some(point) = shift {
        return Ok(Some(
            (point.x != 0.0 || point.y != 0.0).then(|| BoardPatch::translate(current, point)),
        ));
    }
    let bodies = current
        .nodes
        .iter()
        .map(|node| {
            old_nodes.get(node.identity.as_str()).map_or_else(
                || added_geometry.as_ref().expect("placed unmatched node").0,
                |old| old.body,
            )
        })
        .collect();
    let routes = current
        .edges
        .iter()
        .map(|edge| {
            let path = old_edges.get(edge.identity.as_str()).map_or_else(
                || {
                    added_geometry
                        .as_ref()
                        .expect("placed unmatched route")
                        .1
                        .to_vec()
                },
                |old| old.path.clone(),
            );
            (edge.handle, path)
        })
        .collect();
    Ok(Some(Some(BoardPatch {
        bodies,
        routes: BoardRoutes::Geometry(routes),
    })))
}

fn translation<'a>(
    current: &Board<'_>,
    old_nodes: &HashMap<&str, &'a super::BoardNode<'a>>,
    old_edges: &HashMap<&str, &super::BoardEdge>,
) -> Option<Point> {
    let mut shift = None;
    for node in &current.nodes {
        if let Some(before) = old_nodes.get(node.identity.as_str()) {
            let point = Point {
                x: before.body[0] - node.body[0],
                y: before.body[1] - node.body[1],
            };
            if point.x != point.x.trunc()
                || point.y != point.y.trunc()
                || shift.is_some_and(|old| old != point)
            {
                return None;
            }
            shift = Some(point);
        }
    }
    let shift = shift?;
    for edge in &current.edges {
        if let Some(before) = old_edges.get(edge.identity.as_str())
            && (edge.path.len() != before.path.len()
                || edge
                    .path
                    .iter()
                    .zip(&before.path)
                    .any(|(p, old)| p.x + shift.x != old.x || p.y + shift.y != old.y))
        {
            return None;
        }
    }
    OffsetBounds::new(current).contains(shift).then_some(shift)
}

pub(super) fn port_touches([x, y, width, height]: [f64; 4], point: Point) -> bool {
    debug_assert!(x.abs() <= MAX_GRAPH_SIZE && y.abs() <= MAX_GRAPH_SIZE);
    let dx = (x.trunc() - point.x).max(point.x - (x.trunc() + width.trunc()));
    let dy = (y.trunc() - point.y).max(point.y - (y.trunc() + height.trunc()));
    dx.max(dy).abs() <= 1.0
}

fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Top => Direction::Bottom,
        Direction::Right => Direction::Left,
        Direction::Bottom => Direction::Top,
        Direction::Left => Direction::Right,
    }
}
