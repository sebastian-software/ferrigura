// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/equidistance.go.

use super::super::precision_compare;
use super::session::EdgeLengthSession;
use super::{Axis, Refinement, Work, end, start};
use crate::{Error, NodeGeometry, Point};

impl Refinement<'_> {
    pub(super) fn equidistance(&mut self, work: &mut Work) -> Result<bool, Error> {
        let mut scores = EdgeLengthSession::new(self);
        let mut moved_horizontally = false;
        let mut moved_vertically = false;
        for &node in self.order {
            moved_horizontally |= self.center_between(node, Axis::Horizontal, &mut scores, work)?;
            moved_vertically |= self.center_between(node, Axis::Vertical, &mut scores, work)?;
        }
        for (axis, moved) in [
            (Axis::Horizontal, moved_horizontally),
            (Axis::Vertical, moved_vertically),
        ] {
            if !moved {
                continue;
            }
            for _ in 0..5 {
                let mut adjusted = false;
                for &node in self.order {
                    adjusted |= self.center_between(node, axis, &mut scores, work)?;
                }
                if !adjusted {
                    break;
                }
            }
        }
        Ok(moved_horizontally || moved_vertically)
    }

    fn center_between(
        &mut self,
        node: usize,
        axis: Axis,
        scores: &mut EdgeLengthSession,
        work: &mut Work,
    ) -> Result<bool, Error> {
        if self.is_tree_member(node) || self.is_tree_sentinel(node) {
            return Ok(false);
        }
        let Some([back, front]) = self.nearest_along_axis(node, axis) else {
            return Ok(false);
        };
        let blockers = [node, back, front];
        let mut connected = Vec::new();
        for &adjacent in &self.adjacency[node] {
            if blockers.contains(&adjacent)
                || self.compound.as_ref().is_some_and(|compound| {
                    compound.is_enclosing_pair(adjacent, back)
                        || compound.is_enclosing_pair(adjacent, front)
                })
            {
                continue;
            }
            let perpendicular = match axis {
                Axis::Horizontal => matches!(self.orientation(adjacent, node), Some(0 | 4)),
                Axis::Vertical => matches!(self.orientation(adjacent, node), Some(-2 | 2)),
            };
            if perpendicular {
                for moved in self.reachable_with_nears(adjacent, &blockers, work)? {
                    if !connected.contains(&moved) {
                        connected.push(moved);
                    }
                }
            }
        }
        let (node, back, front) = self.enclosing_axis_neighbors(node, back, front, axis);
        let current = &self.nodes[node];
        let size = match axis {
            Axis::Horizontal => current.width,
            Axis::Vertical => current.height,
        };
        let coordinate = ((end(axis, &self.nodes[back]) + start(axis, &self.nodes[front])) / 2.0
            - size / 2.0)
            .round();
        let distance = coordinate - start(axis, current);
        if distance == 0.0 {
            return Ok(false);
        }
        let delta = match axis {
            Axis::Horizontal => Point {
                x: distance,
                y: 0.0,
            },
            Axis::Vertical => Point {
                x: 0.0,
                y: distance,
            },
        };
        let before = self.nodes.clone();
        let baseline = scores.score_base(self, work)?;
        let solo = self.try_center(&[node], delta, &before, baseline, scores, work)?;
        let group = if connected.is_empty() {
            None
        } else {
            connected.push(node);
            self.try_center(&connected, delta, &before, baseline, scores, work)?
        };
        let moving = match (solo, group) {
            (None, None) => return Ok(false),
            (Some(_), None) => &[node][..],
            (Some(solo), Some(group)) if precision_compare(solo, group).is_lt() => &[node][..],
            _ => &connected,
        };
        self.translate_subtrees(moving, delta);
        self.wrap_containers();
        Ok(true)
    }

    fn enclosing_axis_neighbors(
        &self,
        mut node: usize,
        mut back: usize,
        mut front: usize,
        axis: Axis,
    ) -> (usize, usize, usize) {
        let Some(compound) = &self.compound else {
            return (node, back, front);
        };
        let ancestor_back = compound.shared_parent(node, back);
        let ancestor_front = compound.shared_parent(node, front);
        while let Some(parent) = compound.parent(node) {
            if compound.descends_from(back, parent) || compound.descends_from(front, parent) {
                break;
            }
            node = parent;
        }
        while let Some(parent) = compound.parent(back) {
            if Some(parent) == ancestor_back
                || end(axis, &self.nodes[parent]) >= start(axis, &self.nodes[node])
            {
                break;
            }
            back = parent;
        }
        while let Some(parent) = compound.parent(front) {
            if Some(parent) == ancestor_front
                || start(axis, &self.nodes[parent]) <= end(axis, &self.nodes[node])
            {
                break;
            }
            front = parent;
        }
        (node, back, front)
    }

    fn nearest_along_axis(&self, node: usize, axis: Axis) -> Option<[usize; 2]> {
        let current = &self.nodes[node];
        let mut back = None::<usize>;
        let mut front = None::<usize>;
        for &index in &self.adjacency[node] {
            // TALA rejects a neighbor that shares ancestry with the mover.
            // A node is its own ancestor, so a loop host stays in place.
            if index == node
                || self
                    .compound
                    .as_ref()
                    .is_some_and(|compound| compound.is_enclosing_pair(node, index))
            {
                return None;
            }
            let other = &self.nodes[index];
            if end(axis, other) < start(axis, current)
                && back.is_none_or(|old| end(axis, other) > end(axis, &self.nodes[old]))
            {
                back = Some(index);
            }
            if start(axis, other) > end(axis, current)
                && front.is_none_or(|old| start(axis, other) < start(axis, &self.nodes[old]))
            {
                front = Some(index);
            }
        }
        Some([back?, front?])
    }

    fn try_center(
        &mut self,
        moving: &[usize],
        delta: Point,
        before: &[NodeGeometry],
        baseline: f64,
        scores: &mut EdgeLengthSession,
        work: &mut Work,
    ) -> Result<Option<f64>, Error> {
        self.translate_subtrees(moving, delta);
        self.wrap_containers();
        let result = self.validate_move(before, moving, work).and_then(|valid| {
            if !valid {
                return Ok(None);
            }
            let score = scores.score_trial(self, work)?;
            let accepted = score > 0.0 && !precision_compare(score, baseline).is_gt();
            Ok(accepted.then_some(score))
        });
        self.nodes.clone_from_slice(before);
        result
    }
}
