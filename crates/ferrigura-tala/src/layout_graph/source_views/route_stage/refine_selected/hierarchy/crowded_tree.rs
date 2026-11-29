// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/tree_caption_lanes.go.

use super::super::super::tree_lane::tree_midpoints;
use super::{
    Box, Error, GraphArena, MARKER_PITCH, Point, ViewId, boxes_overlap, check_cancel, endpoints,
    length,
};
use crate::balance::collinear_overlap;
use crate::layout_graph::source_views::edge_routes::EdgeRoute;
use crate::layout_graph::{
    Direction,
    geometry::{box_covers as covers, go_max, go_min, source_hypot},
};
use crate::limits::Cancellation;
use crate::quality::loop_inspection::{LoopInspection, inspect_source_loop_clearance};
use crate::{
    node_shape::{PortShape, PortSide, positioned_shape_ports},
    ovg_seed::flat_search::SourceFanFace as Face,
};

#[derive(Clone, Copy)]
struct Branch {
    child: usize,
    parent: usize,
    edge: usize,
    direction: Direction,
    face: Face,
    caption: Box,
}

impl GraphArena {
    pub(crate) fn refine_source_crowded_tree_face(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let Some([a, b]) = self.crowded_tree_branches(view)? else {
            return Ok(());
        };
        if a.parent != b.parent
            || a.face != b.face
            || !boxes_overlap(a.caption, b.caption, 0.0)
            || self.ordered_graph.edges[a.edge].reversed_for_layout
                != self.ordered_graph.edges[b.edge].reversed_for_layout
        {
            return Ok(());
        }

        let canvas = self.crowded_tree_canvas(view)?;
        let before = match inspect_source_loop_clearance(self, view, cancellation) {
            Ok(before) => before,
            Err(_) => return check_cancel(cancellation),
        };
        for branch in [a, b] {
            if let Some(points) = self.straight_tree_caption_lane(branch)?
                && self.try_tree_caption_lane(
                    view,
                    branch.edge,
                    points,
                    canvas,
                    &before,
                    cancellation,
                )?
            {
                return Ok(());
            }
        }
        for branch in [a, b] {
            for points in self.dogleg_tree_caption_lanes(branch)? {
                if self.try_tree_caption_lane(
                    view,
                    branch.edge,
                    points,
                    canvas,
                    &before,
                    cancellation,
                )? {
                    return Ok(());
                }
            }
        }
        check_cancel(cancellation)
    }

    fn crowded_tree_branches(&self, view: ViewId) -> Result<Option<[Branch; 2]>, Error> {
        let graph = self.view(view);
        if graph.is_root_hierarchy
            || graph.nodes.len() > 16
            || graph.edges.len() > 16
            || graph.edges.iter().any(|&edge| {
                let record = &self.ordered_graph.edges[edge];
                record.label.is_some()
                    || record.from == record.to
                    || self.selected_edge_invisible(edge)
                    || record.is_curve
                    || self.selected_edge_has_column(edge)
                    || self.selected_route(edge).len() > 6
            })
        {
            return Ok(None);
        }
        let mut branches = Vec::new();
        let trees = self.node_to_tree(view);
        for &node in &graph.nodes {
            let record = &self.ordered_graph.nodes[node];
            let state = &self.node_state[node];
            if !self.selected_ordinary_rectangle(node)
                || state.is_container
                || record.parent.is_some()
                || self.icon_position(node).is_some()
                || state.sequence.is_some()
                || state.force_hierarchy
            {
                return Ok(None);
            }
            if let Some(label) = &record.label {
                let host = self.source_label_host(node)?;
                if !covers(
                    host.outer,
                    host.caption_box(
                        self.label_position(node).unwrap_or_default(),
                        [label.width, label.height],
                    ),
                ) {
                    return Ok(None);
                }
            }
            let Some(tree) = trees
                .and_then(|index| index.get(&node))
                .map(|id| &self.tree_records[id.0])
            else {
                continue;
            };
            let Some(edge) = tree.sentinel_edge else {
                continue;
            };
            let connection = &self.ordered_graph.edges[edge];
            let parent = if tree.node == connection.from {
                connection.to
            } else {
                connection.from
            };
            let Some(caption) =
                self.source_terminal_caption_box(edge, usize::from(parent == connection.to))?
            else {
                continue;
            };
            let route = self.selected_route(edge);
            let Some(direction @ (Direction::Left | Direction::Right)) = tree.orientation else {
                return Ok(None);
            };
            let [tip, next] = self.crowded_endpoint(edge, parent)?;
            let Some(face @ (Face::Top | Face::Bottom)) =
                Face::identify(&self.selected_node_geometry(parent)?, tip, next)
            else {
                return Ok(None);
            };
            if branches.len() == 2 || route.len() != 3 {
                return Ok(None);
            }
            branches.push(Branch {
                child: tree.node,
                parent,
                edge,
                direction,
                face,
                caption,
            });
        }
        Ok(branches.try_into().ok())
    }

    fn crowded_endpoint(&self, edge: usize, node: usize) -> Result<[Point; 2], Error> {
        let route = self.selected_route(edge);
        if route.len() < 2 {
            return Err(Error::InvalidGraph);
        }
        let endpoint = usize::from(self.ordered_graph.edges[edge].from != node);
        Ok(endpoints(route)[endpoint])
    }

    fn crowded_tree_canvas(&self, view: ViewId) -> Result<Box, Error> {
        let [mut left, mut top, mut right, mut bottom] = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for &node in &self.view(view).nodes {
            let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
            let (x, y) = (body.x.trunc(), body.y.trunc());
            left = go_min(left, x);
            top = go_min(top, y);
            right = go_max(right, x + body.width.trunc());
            bottom = go_max(bottom, y + body.height.trunc());
        }
        Ok(Box {
            x: left - 1.0,
            y: top - 1.0,
            width: right - left + 2.0,
            height: bottom - top + 2.0,
        })
    }

    fn straight_tree_caption_lane(&self, branch: Branch) -> Result<Option<Vec<Point>>, Error> {
        let edge = &self.ordered_graph.edges[branch.edge];
        if self.selected_endpoint_captions(branch.edge)[usize::from(edge.to == branch.child)] {
            return Ok(None);
        }
        let direction = horizontal_face(branch.direction);
        let [tip, next] = self.crowded_endpoint(branch.edge, branch.child)?;
        if Face::identify(&self.selected_node_geometry(branch.child)?, tip, next)
            != Some(direction.opposite())
        {
            return Ok(None);
        }
        let parent = self.selected_node_geometry(branch.parent)?;
        let child = self.selected_node_geometry(branch.child)?;
        let lo = go_max(parent.y, child.y) + MARKER_PITCH / 2.0;
        let hi = go_min(parent.y + parent.height, child.y + child.height) - MARKER_PITCH / 2.0;
        if lo.ceil() > hi.floor() {
            return Ok(None);
        }
        let y = ((lo + hi) / 2.0).round();
        let x = if direction == Face::Right {
            parent.x + parent.width
        } else {
            parent.x
        };
        let mut points = vec![Point { x, y }, Point { x: tip.x, y }];
        if Face::identify(&parent, points[0], points[1]) != Some(direction) {
            return Ok(None);
        }
        if edge.to == branch.parent {
            points.reverse();
        }
        Ok((length(&points) <= length(self.selected_route(branch.edge))).then_some(points))
    }

    fn dogleg_tree_caption_lanes(&self, branch: Branch) -> Result<Vec<Vec<Point>>, Error> {
        let parent = self.selected_node_geometry(branch.parent)?;
        let child = self.selected_node_geometry(branch.child)?;
        let direction = horizontal_face(branch.direction);
        let child_face = direction.opposite();
        let [tip, next] = self.crowded_endpoint(branch.edge, branch.child)?;
        if Face::identify(&child, tip, next) != Some(child_face) {
            return Ok(Vec::new());
        }
        let parent_box = Box {
            x: parent.x,
            y: parent.y,
            width: parent.width,
            height: parent.height,
        };
        let side = if direction == Face::Left {
            PortSide::Left
        } else {
            PortSide::Right
        };
        let existing = self.selected_route(branch.edge);
        let mut trials = Vec::new();
        for port in
            positioned_shape_ports(PortShape::Square, &parent).filter(|port| port.side == side)
        {
            for offset in [0.0, -MARKER_PITCH, MARKER_PITCH] {
                let [mut first, mut last] =
                    tree_midpoints(parent_box, branch.direction, port.point, tip);
                first.x += offset;
                last.x += offset;
                if Face::identify(&parent, port.point, first) != Some(direction)
                    || Face::identify(&child, tip, last) != Some(child_face)
                    || first.y == last.y
                {
                    continue;
                }
                let mut points = vec![port.point, first, last, tip];
                if self.ordered_graph.edges[branch.edge].to == branch.parent {
                    points.reverse();
                }
                if length(&points) <= length(existing) {
                    trials.push(points);
                }
            }
        }
        Ok(trials)
    }

    fn try_tree_caption_lane(
        &mut self,
        view: ViewId,
        edge: usize,
        points: Vec<Point>,
        canvas: Box,
        before: &LoopInspection,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let route = self.edge_routes.get_mut(&edge).ok_or(Error::InvalidGraph)?;
        let original = std::mem::replace(route, points.into());
        let mut trial = RouteTrial {
            arena: self,
            edge,
            original: Some(original),
        };
        let clear = trial.arena.tree_caption_lane_clear(
            view,
            edge,
            trial.original.as_ref().unwrap(),
            canvas,
            before,
            cancellation,
        )?;
        if clear {
            trial.original = None;
        }
        Ok(clear)
    }

    fn tree_caption_lane_clear(
        &self,
        view: ViewId,
        edge: usize,
        original: &[Point],
        canvas: Box,
        before: &LoopInspection,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let points = self.selected_route(edge);
        let record = &self.ordered_graph.edges[edge];
        for (node, original_tip) in [
            (record.from, original[0]),
            (record.to, original[original.len() - 1]),
        ] {
            let [tip, _] = self.crowded_endpoint(edge, node)?;
            if tip == original_tip {
                continue;
            }
            for &other in &self.ordered_graph.nodes[node].incident_edges {
                if other != edge {
                    let [port, _] = self.crowded_endpoint(other, node)?;
                    if source_hypot(tip.x - port.x, tip.y - port.y) < MARKER_PITCH {
                        return Ok(false);
                    }
                }
            }
        }
        let Some(moved) = self.edge_label_ink(edge, points)? else {
            return Ok(false);
        };
        if moved.iter().any(|part| !covers(canvas, part.area)) {
            return Ok(false);
        }
        let graph = self.view(view);
        for &other in &graph.edges {
            if edge == other {
                continue;
            }
            let route = self.selected_route(other);
            let Some(stationary) = self.edge_label_ink(other, route)? else {
                return Ok(false);
            };
            if !self.tree_markers_clear(edge, points, stationary.iter().map(|part| part.area))
                || !self.tree_markers_clear(other, route, moved.iter().map(|part| part.area))
                || points.windows(2).any(|pair| {
                    route
                        .windows(2)
                        .any(|other| collinear_overlap(pair, other) > 0.0)
                })
            {
                return Ok(false);
            }
        }
        let mut captions = Vec::new();
        for &edge in &graph.edges {
            for endpoint in 0..2 {
                let Some(caption) = self.source_terminal_caption_box(edge, endpoint)? else {
                    continue;
                };
                let margin = Box {
                    x: caption.x - 1.0,
                    y: caption.y - 1.0,
                    width: caption.width + 2.0,
                    height: caption.height + 2.0,
                };
                for &node in &graph.nodes {
                    let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
                    if boxes_overlap(margin, body, 0.0) {
                        return Ok(false);
                    }
                }
                if captions
                    .iter()
                    .any(|&other| boxes_overlap(margin, other, 0.0))
                {
                    return Ok(false);
                }
                captions.push(caption);
            }
        }
        match inspect_source_loop_clearance(self, view, cancellation) {
            Ok(after) => Ok(after.preserves(before)),
            Err(_) => check_cancel(cancellation).map(|()| false),
        }
    }

    fn tree_markers_clear(
        &self,
        edge: usize,
        points: &[Point],
        areas: impl Iterator<Item = Box> + Clone,
    ) -> bool {
        if points.len() < 2 {
            return false;
        }
        endpoints(points)
            .into_iter()
            .enumerate()
            .all(|(endpoint, points)| {
                self.hierarchy_marker_box(edge, endpoint, points)
                    .is_ok_and(|marker| {
                        marker.is_none_or(|marker| {
                            !areas.clone().any(|area| boxes_overlap(marker, area, 0.0))
                        })
                    })
            })
    }
}
struct RouteTrial<'a> {
    arena: &'a mut GraphArena,
    edge: usize,
    original: Option<EdgeRoute>,
}

impl Drop for RouteTrial<'_> {
    fn drop(&mut self) {
        if let Some(original) = self.original.take() {
            self.arena.edge_routes.insert(self.edge, original);
        }
    }
}

fn horizontal_face(direction: Direction) -> Face {
    match direction {
        Direction::Left => Face::Left,
        Direction::Right => Face::Right,
        _ => unreachable!("crowded tree branches have horizontal placement"),
    }
}
