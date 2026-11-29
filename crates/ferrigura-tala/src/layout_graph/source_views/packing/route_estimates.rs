// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/binpack.go.

use std::collections::HashSet;

use super::super::cluster_optimization::source_mul_add;
use super::{Error, GraphArena, NODE_GAP, ViewId, WorkGuard, finish, step};
use crate::Point;
use crate::graph_bounds::node_bounding_box_values;
use crate::layout_graph::{geometry::box_overlaps_line, leaf_clusters::Arrangement};
use crate::ovg_seed::slingshot::Orientation;
use crate::quality::Box;

type Segment = [Point; 2];

impl GraphArena {
    pub(super) fn packing_estimate_routes(
        &self,
        view: ViewId,
        nodes: &[usize],
        smallest_gaps: [f64; 2],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<Segment>, Error> {
        let mut segments = Vec::new();
        let mut seen = HashSet::new();
        for &node in nodes {
            step(work)?;
            for &edge in &self.ordered_graph.nodes[node].incident_edges {
                step(work)?;
                if seen.insert(edge) {
                    self.packing_estimate_edge(view, edge, smallest_gaps, &mut segments, work)?;
                }
            }
        }
        finish(work)?;
        Ok(segments)
    }

    fn packing_estimate_edge(
        &self,
        view: ViewId,
        edge: usize,
        [smallest_x, smallest_y]: [f64; 2],
        segments: &mut Vec<Segment>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        let edge = &self.ordered_graph.edges[edge];
        let [from, to] = [self.packing_body(edge.from)?, self.packing_body(edge.to)?];
        let orientation = Orientation::between_boxes(from, to);
        if orientation.diagonal().is_none()
            && !self.node_state[edge.from].is_cluster_vessel
            && !self.node_state[edge.to].is_cluster_vessel
        {
            let [from, to] = [center(from), center(to)];
            if matches!(orientation, Orientation::Left | Orientation::Right)
                && (from.x - to.x).abs() > smallest_x
                || matches!(orientation, Orientation::Top | Orientation::Bottom)
                    && (from.y - to.y).abs() > smallest_y
            {
                segments.push([from, to]);
            }
            return Ok(());
        }

        let sources = self.packing_edge_endpoints(view, edge.from, from)?;
        let targets = self.packing_edge_endpoints(view, edge.to, to)?;
        for from in sources.iter().flatten().copied() {
            for to in targets.iter().flatten().copied() {
                step(work)?;
                let x_then_y = Point { x: to.x, y: from.y };
                let y_then_x = Point { x: from.x, y: to.y };
                let mid_x = ((from.x + to.x) / 2.0).round();
                let mid_y = ((from.y + to.y) / 2.0).round();
                segments.extend([
                    [from, y_then_x],
                    [y_then_x, to],
                    [from, x_then_y],
                    [x_then_y, to],
                    [
                        Point {
                            x: mid_x,
                            y: from.y,
                        },
                        Point { x: mid_x, y: to.y },
                    ],
                    [
                        Point {
                            x: from.x,
                            y: mid_y,
                        },
                        Point { x: to.x, y: mid_y },
                    ],
                ]);
            }
        }
        finish(work)
    }

    fn packing_edge_endpoints(
        &self,
        view: ViewId,
        node: usize,
        body: Box,
    ) -> Result<[Option<Point>; 2], Error> {
        let center = center(body);
        if !self.node_state[node].is_cluster_vessel {
            return Ok([Some(center), None]);
        }
        let cluster = self
            .clusters(view)
            .get(&node)
            .and_then(|&id| self.cluster_records.get(id.0))
            .ok_or(Error::InvalidGraph)?;
        let vessel = cluster.vessel.ok_or(Error::InvalidGraph)?;
        let (min, max) =
            node_bounding_box_values(self.bounds_node(vessel).ok_or(Error::InvalidGraph)?)
                .map_err(|err| err.into_layout_error())?;
        let points = match cluster.arrangement {
            Some(Arrangement::Row) => [
                Point {
                    x: min.x,
                    y: center.y,
                },
                Point {
                    x: max.x,
                    y: center.y,
                },
            ],
            Some(Arrangement::Column) => [
                Point {
                    x: center.x,
                    y: min.y,
                },
                Point {
                    x: center.x,
                    y: max.y,
                },
            ],
            None => return Ok([None, None]),
        };
        Ok(points.map(Some))
    }

    pub(super) fn packing_blocks_routes(
        &self,
        view: ViewId,
        moving: &[usize],
        packed: &[Vec<usize>],
        packed_segments: &[Segment],
        smallest_gaps: [f64; 2],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let moving_segments = self.packing_estimate_routes(view, moving, smallest_gaps, work)?;
        for nodes in packed {
            step(work)?;
            if self.packing_nodes_block(nodes, &moving_segments, work)? {
                finish(work)?;
                return Ok(true);
            }
        }
        let blocked = self.packing_nodes_block(moving, packed_segments, work)?;
        finish(work)?;
        Ok(blocked)
    }

    fn packing_nodes_block(
        &self,
        nodes: &[usize],
        segments: &[Segment],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for &node in nodes {
            step(work)?;
            for &[from, to] in segments {
                step(work)?;
                if box_overlaps_line(self.packing_body(node)?, from, to, NODE_GAP) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

fn center(body: Box) -> Point {
    Point {
        x: source_mul_add(body.width, 0.5, body.x),
        y: source_mul_add(body.height, 0.5, body.y),
    }
}
