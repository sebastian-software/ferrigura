// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/gapreduction.go and layoutgraph/node.go.

use super::{
    Box, CompactionAxis, Error, GapDirection, GapReduction, GraphArena, HashSet, IDEAL_GAP, Point,
    ViewId, body,
};
use crate::layout_graph::geometry::{go_max, go_min};

impl GapReduction {
    fn forward(self) -> bool {
        matches!(self.direction, GapDirection::Forward)
    }

    pub(super) fn opposite(self) -> Self {
        Self {
            direction: if self.forward() {
                GapDirection::Backward
            } else {
                GapDirection::Forward
            },
            recover_symmetry: false,
            ..self
        }
    }

    pub(super) fn offset(self, value: f64) -> f64 {
        if self.forward() { value } else { -value }
    }

    pub(super) fn displacement(self, value: f64) -> Point {
        match self.axis {
            CompactionAxis::Horizontal => Point { x: value, y: 0.0 },
            CompactionAxis::Vertical => Point { x: 0.0, y: value },
        }
    }

    pub(super) fn side(self) -> usize {
        match (self.axis, self.direction) {
            (CompactionAxis::Vertical, GapDirection::Backward) => 0,
            (CompactionAxis::Horizontal, GapDirection::Forward) => 1,
            (CompactionAxis::Vertical, GapDirection::Forward) => 2,
            (CompactionAxis::Horizontal, GapDirection::Backward) => 3,
        }
    }

    fn extents(self, bounds: Box) -> [[f64; 2]; 2] {
        let x = [bounds.x, bounds.right()];
        let y = [bounds.y, bounds.bottom()];
        match self.axis {
            CompactionAxis::Horizontal => [x, y],
            CompactionAxis::Vertical => [y, x],
        }
    }

    fn before_after<T>(self, behind: T, ahead: T) -> (T, T) {
        if self.forward() {
            (behind, ahead)
        } else {
            (ahead, behind)
        }
    }

    pub(super) fn gap(self, behind: Box, ahead: Box) -> f64 {
        let (left, right) = self.before_after(self.extents(behind)[0], self.extents(ahead)[0]);
        right[0] - left[1]
    }

    pub(super) fn container_gap(self, moving: Box, inner: Box) -> f64 {
        let [start, end] = self.extents(moving)[0];
        let [inner_start, inner_end] = self.extents(inner)[0];
        if self.forward() {
            inner_end - end
        } else {
            start - inner_start
        }
    }

    fn key(self, bounds: Box) -> f64 {
        self.extents(bounds)[0][usize::from(!self.forward())]
    }

    fn better(self, first: f64, second: f64) -> bool {
        if self.forward() {
            first < second
        } else {
            first > second
        }
    }

    pub(super) fn nearest_connected(
        self,
        arena: &GraphArena,
        node: usize,
    ) -> Result<Option<usize>, Error> {
        let original = body(arena, node)?;
        let mut nearest = None;
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            let edge = &arena.ordered_graph.edges[edge];
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            let bounds = body(arena, adjacent)?;
            let key = self.key(bounds);
            let boundary = self.key_for_near_side(original);
            if self.better(key, boundary) {
                continue;
            }
            if nearest.is_none_or(|(_, best)| self.better(key, best)) {
                nearest = Some((adjacent, key));
            }
        }
        Ok(nearest.map(|(node, _)| node))
    }

    fn key_for_near_side(self, bounds: Box) -> f64 {
        self.extents(bounds)[0][usize::from(self.forward())]
    }

    pub(super) fn nearest_between(
        self,
        arena: &GraphArena,
        view: ViewId,
        behind: usize,
        ahead: usize,
        excluded: &[usize],
    ) -> Result<Option<usize>, Error> {
        let first_ancestors = std::iter::successors(arena.owning_container(behind), |&node| {
            arena.owning_container(node)
        })
        .collect::<HashSet<_>>();
        let shared = std::iter::successors(arena.owning_container(ahead), |&node| {
            arena.owning_container(node)
        })
        .find(|node| first_ancestors.contains(node));
        let original = body(arena, behind)?;
        let other = body(arena, ahead)?;
        let origin = Point {
            x: original.x,
            y: original.y,
        };

        let between_key = |node| -> Result<Option<f64>, Error> {
            if node == behind || node == ahead || arena.owning_container(node) != shared {
                return Ok(None);
            }
            let bounds = body(arena, node)?;
            let padding = arena.node_gap_counted(behind, node, origin, &mut 0)? as f64;
            let [along, across] = self.extents(bounds);
            let [first, cross_first] = self.extents(original);
            let [second, _] = self.extents(other);
            let (left, right) = self.before_after(first, second);
            if across[1] < cross_first[0] - padding
                || across[0] > cross_first[1] + padding
                || along[1] < left[1]
                || along[0] > right[0]
            {
                return Ok(None);
            }
            Ok(Some(self.key(bounds)))
        };
        let nearest = |nodes: Vec<usize>, unordered| -> Result<(Option<usize>, bool), Error> {
            let mut best = None;
            let mut unique = true;
            for node in nodes {
                let Some(key) = between_key(node)? else {
                    continue;
                };
                if unordered && key.is_nan() {
                    return Ok((None, false));
                }
                if best.is_none_or(|(_, best_key)| self.better(key, best_key)) {
                    best = Some((node, key));
                    unique = true;
                } else if best.is_some_and(|(_, best_key)| key == best_key) {
                    unique = false;
                }
            }
            Ok((best.map(|(node, _)| node), unique))
        };
        let (best, unique) = nearest(arena.source_connected_node_set(view, ahead, excluded), true)?;
        if unique {
            return Ok(best);
        }
        Ok(nearest(arena.source_connected_nodes(view, ahead, excluded), false)?.0)
    }

    pub(super) fn pull_candidates(
        self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        nearest: usize,
        connected: &[usize],
    ) -> Result<Vec<usize>, Error> {
        let connected = connected.iter().copied().collect::<HashSet<_>>();
        let (left, right) = self.before_after(body(arena, node)?, body(arena, nearest)?);
        let [left, left_across] = self.extents(left);
        let [right, right_across] = self.extents(right);
        let mut candidates = vec![node];
        for &other in &arena.view(view).nodes {
            if other == node || other == nearest || connected.contains(&other) {
                continue;
            }
            let [along, across] = self.extents(body(arena, other)?);
            if along[0] >= left[1]
                && along[1] <= right[0]
                && across[0] <= go_max(left_across[0], right_across[0])
                && across[1] >= go_min(left_across[1], right_across[1])
            {
                candidates.push(other);
            }
        }
        Ok(candidates)
    }

    pub(super) fn sibling_delta(
        self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
    ) -> Result<Option<f64>, Error> {
        let bounds = body(arena, node)?;
        let [start, end] = self.extents(bounds)[0];
        let scope = arena.owning_container(node);
        let mut least = f64::INFINITY;
        if let Some(siblings) = arena.containers(view).get(&scope) {
            for &other in siblings {
                if other != node {
                    let [other_start, other_end] = self.extents(body(arena, other)?)[0];
                    let distance = if self.forward() {
                        (other_start - IDEAL_GAP) - end
                    } else {
                        start - (other_end + IDEAL_GAP)
                    };
                    if distance > 0.0 && distance < least {
                        least = distance;
                    }
                }
            }
        }
        Ok((least != f64::INFINITY).then(|| self.offset(least)))
    }
}

#[cfg(test)]
mod nearest_tests;
