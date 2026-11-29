// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{binpack,bounds,guard}.go.

use super::{Error, GraphArena, NODE_GAP, ViewId, WorkGuard, finish, step};
use crate::Point;
use crate::geometry::Box;
use crate::graph_bounds::{source_packing_body_bounds, source_packing_bounds};
use crate::layout_graph::geometry::go_min;
use crate::{node_shape::D2ShapeKind, ovg_seed::slingshot::Orientation};

impl GraphArena {
    pub(super) fn packing_bounds(
        &self,
        nodes: &[usize],
        fixed: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        source_packing_bounds(nodes, |slot| self.bounds_node(slot), fixed, work)
            .map(|(top_left, bottom_right)| [top_left, bottom_right])
            .map_err(|error| error.into_layout_error())
    }

    pub(super) fn packing_body_bounds(
        &self,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        source_packing_body_bounds(self.bounds_node(node).ok_or(Error::InvalidGraph)?, work)
            .map(|(top_left, bottom_right)| [top_left, bottom_right])
            .map_err(|error| error.into_layout_error())
    }

    pub(super) fn packing_root_origin(
        &self,
        view: ViewId,
        root: Option<usize>,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Point, Error> {
        let [min, max] = self.packing_bounds(children, true, work)?;
        let origin = if let Some(root) = root {
            let area = self.packing_body(root)?;
            self.source_shape_kind(root).inside_placement(
                Point {
                    x: area.x,
                    y: area.y,
                },
                [area.width, area.height],
                [max.x - min.x, max.y - min.y],
                self.container_padding(view, Some(root), false),
            )
        } else {
            min
        };
        finish(work)?;
        Ok(origin)
    }

    pub(super) fn packing_smallest_deltas(
        &self,
        groups: &[Vec<usize>],
        work: &mut WorkGuard<'_>,
    ) -> Result<[f64; 2], Error> {
        let [mut x, mut y] = [f64::INFINITY; 2];
        for group in groups {
            step(work)?;
            let [min, max] = self.packing_bounds(group, false, work)?;
            x = go_min(x, max.x - min.x);
            y = go_min(y, max.y - min.y);
        }
        finish(work)?;
        Ok([x, y])
    }

    pub(super) fn packing_hierarchy_boxes(
        &self,
        groups: &[Vec<usize>],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<[Point; 2]>, Error> {
        let mut boxes = Vec::new();
        for nodes in groups {
            step(work)?;
            let first = *nodes.first().ok_or(Error::InvalidGraph)?;
            if self.node_state[first].hierarchy.is_some() {
                boxes.push(self.packing_bounds(nodes, false, work)?);
            }
        }
        finish(work)?;
        Ok(boxes)
    }

    pub(super) fn packing_placement_candidates(
        &self,
        nodes: &[usize],
        root: Option<usize>,
        consider_within: bool,
        routes_placed: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<Point>, Error> {
        let mut candidates = Vec::new();
        let mut in_container = Vec::new();
        for &node in nodes {
            step(work)?;
            let record = &self.ordered_graph.nodes[node];
            if record.parent != root {
                continue;
            }
            in_container.push(node);
            if !consider_within {
                continue;
            }
            let rect = self.packing_body(node)?;
            let side_delta = if self.source_shape_kind(node) == D2ShapeKind::Table {
                120.0
            } else {
                NODE_GAP
            };
            let mut blocked = [false; 3];
            if !routes_placed {
                for &edge in &record.incident_edges {
                    step(work)?;
                    let adjacent = self.packing_adjacent(node, edge);
                    if let Ok(peer) = self.packing_body(adjacent) {
                        match Orientation::between_boxes(rect, peer) {
                            Orientation::Left => blocked[0] = true,
                            Orientation::Top => blocked[1] = true,
                            Orientation::TopLeft => blocked[2] = true,
                            _ => {}
                        }
                    }
                    if blocked.into_iter().all(|value| value) {
                        break;
                    }
                }
            }
            candidates.extend(
                [
                    Point {
                        x: rect.right() + side_delta,
                        y: rect.y,
                    },
                    Point {
                        x: rect.x,
                        y: rect.bottom() + NODE_GAP,
                    },
                    Point {
                        x: rect.right() + side_delta,
                        y: rect.bottom(),
                    },
                ]
                .into_iter()
                .zip(blocked)
                .filter_map(|(candidate, blocked)| (!blocked).then_some(candidate)),
            );
        }

        let [min, max] = self.packing_bounds(&in_container, true, work)?;
        candidates.extend([
            Point { x: max.x, y: min.y },
            max,
            Point { x: min.x, y: max.y },
            Point {
                x: max.x + NODE_GAP,
                y: min.y,
            },
            Point {
                x: max.x + NODE_GAP,
                y: max.y,
            },
            Point {
                x: min.x,
                y: max.y + NODE_GAP,
            },
        ]);
        finish(work)?;
        Ok(candidates)
    }

    pub(super) fn packing_body(&self, slot: usize) -> Result<Box, Error> {
        let body = &self.ordered_graph.nodes[slot];
        let position = self.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
        Ok(Box {
            x: position.x,
            y: position.y,
            width: body.width,
            height: body.height,
        })
    }

    pub(super) fn packing_adjacent(&self, node: usize, edge: usize) -> usize {
        let edge = &self.ordered_graph.edges[edge];
        if edge.from == node {
            edge.to
        } else {
            edge.from
        }
    }
}

pub(super) fn point_in_packed_hierarchy(
    boxes: &[[Point; 2]],
    point: Point,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    for &[min, max] in boxes {
        step(work)?;
        if min.x <= point.x && point.x <= max.x && min.y <= point.y && point.y <= max.y {
            return Ok(true);
        }
    }
    finish(work)?;
    Ok(false)
}
