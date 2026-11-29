// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/guard.go and internal/layoutgraph/{cluster,sequence}.go.

use crate::geometry::source_mul_add;

use std::collections::HashSet;

use super::super::{ClusterId, SequenceId, nested_geometry::cluster_dimensions};
use super::controller::{offset, translate};
use super::{Error, GraphArena, ViewId, WorkError, WorkGuard, finish, step};
use crate::Point;
use crate::layout_graph::{Arrangement, geometry::go_max, source_sequences::sequence_advance};

impl GraphArena {
    pub(super) fn sync_rejected_packing_groups(
        &mut self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        if !self.clusters(view).is_empty() {
            for row in 0..self.view(view).nodes.len() {
                step(work)?;
                self.packing_reverse_dfs(self.view(view).nodes[row], work, |arena, node, work| {
                    if arena.node_state[node].is_cluster_vessel {
                        let cluster =
                            *arena.clusters(view).get(&node).ok_or(Error::InvalidGraph)?;
                        arena.packing_sync_cluster(cluster, work)?;
                    }
                    Ok(())
                })?;
            }
        }
        finish(work)?;
        if !self.sequences(view).is_empty() {
            for row in 0..self.view(view).nodes.len() {
                step(work)?;
                self.packing_reverse_dfs(self.view(view).nodes[row], work, |arena, node, work| {
                    if let Some(&sequence) = arena.sequences(view).get(&node) {
                        arena.packing_sync_sequence(sequence, work)?;
                    }
                    Ok(())
                })?;
            }
        }
        finish(work)
    }

    fn packing_reverse_dfs(
        &mut self,
        root: usize,
        work: &mut WorkGuard<'_>,
        mut visit: impl FnMut(&mut Self, usize, &mut WorkGuard<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut stack = vec![(root, 0, 0)];
        let mut active = HashSet::from([root]);
        while let Some((node, phase, index)) = stack.last_mut() {
            step(work)?;
            let node = *node;
            let state = &self.node_state[node];
            let view = state.graph.ok_or(Error::InvalidGraph)?;
            let row = match *phase {
                0 if state.is_container => {
                    self.containers(view).get(&Some(node)).map(Vec::as_slice)
                }
                0 => None,
                1 if state.is_cluster_vessel => {
                    let id = self.clusters(view).get(&node).ok_or(Error::InvalidGraph)?;
                    Some(self.cluster_records[id.0].nodes.as_slice())
                }
                1 => self
                    .sequences(view)
                    .get(&node)
                    .map(|id| self.sequence_records[id.0].nodes.as_slice()),
                _ => {
                    visit(self, node, work)?;
                    active.remove(&node);
                    stack.pop();
                    continue;
                }
            };
            if let Some(&child) = row.and_then(|row| row.get(*index)) {
                *index += 1;
                if !active.insert(child) {
                    return Err(Error::InvalidGraph);
                }
                stack.push((child, 0, 0));
            } else {
                *phase += 1;
                *index = 0;
            }
        }
        finish(work)
    }

    fn packing_sync_cluster(
        &mut self,
        id: ClusterId,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        let cluster = &self.cluster_records[id.0];
        let vessel = cluster.vessel.ok_or(Error::InvalidGraph)?;
        let maximums = |arena: &Self, work: &mut WorkGuard<'_>| -> Result<[f64; 2], Error> {
            let mut dimensions = [0., 0.];
            for &node in &arena.cluster_records[id.0].nodes {
                step(work)?;
                dimensions[0] = go_max(dimensions[0], arena.ordered_graph.nodes[node].width);
            }
            for &node in &arena.cluster_records[id.0].nodes {
                step(work)?;
                dimensions[1] = go_max(dimensions[1], arena.ordered_graph.nodes[node].height);
            }
            finish(work)?;
            Ok(dimensions)
        };
        if !cluster.fixed_size {
            let size = maximums(self, work)?;
            for &node in &self.cluster_records[id.0].nodes {
                step(work)?;
                let body = &mut self.ordered_graph.nodes[node];
                [body.width, body.height] = size;
            }
        }
        let size = maximums(self, work)?;
        let cluster = &self.cluster_records[id.0];
        let Some(arrangement) = cluster.arrangement else {
            return finish(work);
        };
        let [width, height] =
            cluster_dimensions(arrangement, size, cluster.nodes.len(), cluster.padding)?;
        let body = &mut self.ordered_graph.nodes[vessel];
        [body.width, body.height] = [width, height];
        let Some(origin) = self.node_state[vessel].top_left else {
            return finish(work);
        };
        let row = arrangement == Arrangement::Row;
        let (mut axis, center) = if row {
            (origin.x, source_mul_add(height, 0.5, origin.y))
        } else {
            (origin.y, source_mul_add(width, 0.5, origin.x))
        };
        let (count, padding) = (cluster.nodes.len(), cluster.padding);
        for index in 0..count {
            step(work)?;
            let node = self.cluster_records[id.0].nodes[index];
            let body = &self.ordered_graph.nodes[node];
            let [width, height] = [body.width, body.height];
            if let Some(original) = self.node_state[node].top_left {
                let delta = if row {
                    Point {
                        x: axis - original.x,
                        y: (center - source_mul_add(height, 0.5, original.y)).round(),
                    }
                } else {
                    Point {
                        x: (center - source_mul_add(width, 0.5, original.x)).round(),
                        y: axis - original.y,
                    }
                };
                self.packing_translate_descendants(node, delta, work)?;
            } else {
                let origin = if row {
                    Point {
                        x: axis,
                        y: source_mul_add(-height, 0.5, center).round(),
                    }
                } else {
                    Point {
                        x: source_mul_add(-width, 0.5, center).round(),
                        y: axis,
                    }
                };
                self.node_state[node].top_left = Some(origin);
                self.packing_position_children(node, work)?;
            }
            axis += if row {
                width + padding
            } else {
                height + padding
            };
        }
        finish(work)
    }

    fn packing_sync_sequence(
        &mut self,
        id: SequenceId,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        let record = &self.sequence_records[id.0];
        let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
        let [mut width, mut height, mut x] = [0., 0., 0.];
        for &node in &record.nodes {
            step(work)?;
            let step = &self.ordered_graph.nodes[node];
            width = go_max(width, x + go_max(0., step.width));
            height = go_max(height, go_max(0., step.height));
            x += sequence_advance(step.width);
        }
        let body = &mut self.ordered_graph.nodes[vessel];
        [body.width, body.height] = [width, height];
        if let Some(mut position) = self.node_state[vessel].top_left {
            for &node in &record.nodes {
                step(work)?;
                self.node_state[node].top_left = Some(position);
                position.x += sequence_advance(self.ordered_graph.nodes[node].width);
            }
        }
        finish(work)
    }

    fn packing_translate_descendants(
        &mut self,
        node: usize,
        delta: Point,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        if delta.x == 0.0 && delta.y == 0.0 {
            return Ok(());
        }
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        translate(self, node, delta)?;
        for node in self
            .all_descendants_with_work(view, Some(node), true, work)
            .map_err(WorkError::into_layout_error)?
        {
            step(work)?;
            translate(self, node, delta)?;
        }
        finish(work)
    }

    fn packing_position_children(
        &mut self,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        if !self.node_state[node].is_container {
            return Ok(());
        }
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let children = self
            .containers(view)
            .get(&Some(node))
            .cloned()
            .unwrap_or_default();
        let [min, max] = self.packing_frame_children_bounds(node, &children, work)?;
        let body = self.packing_body(node)?;
        let inside = self.source_shape_kind(node).inside_placement(
            Point {
                x: body.x,
                y: body.y,
            },
            [body.width, body.height],
            [max.x - min.x, max.y - min.y],
            [0.; 4],
        );
        let delta = offset(inside, min);
        for child in children {
            self.packing_translate_descendants(child, delta, work)?;
        }
        finish(work)
    }
}
