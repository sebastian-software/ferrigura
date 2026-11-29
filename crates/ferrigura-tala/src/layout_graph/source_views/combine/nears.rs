// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{combine,guard}.go.

use super::{GraphArena, ViewId, source_mul_add, step, subtract};
use crate::layout_graph::MAX_NODES;
use crate::limits::{WorkError, WorkGuard};
use crate::{Error, Point, go_sort};

const SIDES: [Point; 4] = [
    Point { x: 1.0, y: 0.0 },
    Point { x: -1.0, y: 0.0 },
    Point { x: 0.0, y: 1.0 },
    Point { x: 0.0, y: -1.0 },
];

impl GraphArena {
    pub(super) fn component_near_candidates(
        &self,
        master: ViewId,
        moving: ViewId,
        packed: ViewId,
        top_left: Point,
        work: &mut WorkGuard<'_>,
    ) -> Result<(Vec<Point>, Option<Point>), Error> {
        let mut hints = NearHints {
            arena: self,
            packed,
            top_left,
            candidates: Vec::new(),
            ideal: Point { x: 0.0, y: 0.0 },
            count: 0,
        };
        for &node in &self.view(moving).nodes {
            step(work)?;
            hints.add_hints(node, node, work)?;
            let children = self
                .all_descendants_with_work(master, Some(node), true, work)
                .map_err(WorkError::into_layout_error)?;
            for child in children {
                step(work)?;
                hints.add_hints(child, node, work)?;
            }
        }
        let ideal = (hints.count > 0).then(|| Point {
            x: hints.ideal.x / hints.count as f64,
            y: hints.ideal.y / hints.count as f64,
        });
        Ok((hints.candidates, ideal))
    }

    fn combine_ordered_nears(
        &self,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let row = &self.node_state[node].nears;
        if row.len() > MAX_NODES {
            return Err(Error::InvalidGraph);
        }
        let mut ordered = Vec::with_capacity(row.len());
        for &near in row {
            step(work)?;
            ordered.push(near);
        }
        let mut width = ordered.len();
        while width > 1 {
            for _ in &ordered {
                step(work)?;
            }
            width = width.div_ceil(2);
        }
        go_sort::sort(&mut ordered, |a, b| {
            self.ordered_graph.nodes[a].id < self.ordered_graph.nodes[b].id
        });
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(ordered)
    }
}

struct NearHints<'a> {
    arena: &'a GraphArena,
    packed: ViewId,
    top_left: Point,
    candidates: Vec<Point>,
    ideal: Point,
    count: u32,
}

impl NearHints<'_> {
    fn add_hints(
        &mut self,
        node: usize,
        root: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        if self.arena.node_state[node].nears.is_empty() {
            return Ok(());
        }
        for near in self.arena.combine_ordered_nears(node, work)? {
            step(work)?;
            if self.arena.node_state[near].graph != Some(self.packed) {
                continue;
            }
            let delta = subtract(self.center(near)?, self.center(node)?);
            self.ideal.x += self.top_left.x + delta.x;
            self.ideal.y += self.top_left.y + delta.y;
            self.count += 1;
            self.add_sides(node, near, delta, work)?;
            let mut outer = near;
            while let Some(parent) = self.arena.owning_container(outer)
                && self.arena.node_state[parent].graph == Some(self.packed)
            {
                step(work)?;
                outer = parent;
            }
            if root != node || outer != near {
                self.add_sides(root, outer, delta, work)?;
            }
        }
        Ok(())
    }

    fn add_sides(
        &mut self,
        node: usize,
        near: usize,
        delta: Point,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let center = self.center(near)?;
        let origin = self.arena.node_state[node]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        let body = &self.arena.ordered_graph.nodes[node];
        let anchor = &self.arena.ordered_graph.nodes[near];
        for side in SIDES {
            let mut point = Point {
                x: origin.x + delta.x,
                y: origin.y + delta.y,
            };
            if side.x != 0.0 {
                point.x = source_mul_add(
                    (body.width + anchor.width) * side.x,
                    0.5,
                    source_mul_add(-body.width, 0.5, center.x),
                );
            } else {
                point.y =
                    center.y - body.height / 2.0 + side.y * (body.height + anchor.height) / 2.0;
            }
            let mut units = 0;
            let gap = self.arena.node_gap_counted(node, near, point, &mut units)? as f64;
            work.add(units + 1).map_err(WorkError::into_layout_error)?;
            self.candidates.push(Point {
                x: source_mul_add(side.x, gap, self.top_left.x + point.x - origin.x),
                y: source_mul_add(side.y, gap, self.top_left.y + point.y - origin.y),
            });
        }
        Ok(())
    }

    fn center(&self, node: usize) -> Result<Point, Error> {
        let pos = self.arena.node_state[node]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        let body = &self.arena.ordered_graph.nodes[node];
        Ok(Point {
            x: source_mul_add(body.width, 0.5, pos.x),
            y: source_mul_add(body.height, 0.5, pos.y),
        })
    }
}
