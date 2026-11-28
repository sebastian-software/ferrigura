// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/{alignment,metrics,symmetry}.go,
// internal/placementcost/axis.go and lib/geo/orientation.go.

use super::super::precision_compare;
use super::{Axis, Bounds, Refinement, Work, end, start};
use crate::{Error, NodeGeometry, Point};

const AXIS_ALIGNMENT_TOLERANCE: f64 = 1.0;
const CONNECTED_NODE_GAP: f64 = 60.0;

impl Refinement<'_> {
    pub(super) fn align(&mut self, work: &mut Work) -> Result<(), Error> {
        // Align reuses one D2 transaction. Existing overlap exceptions stay
        // anchored to its first snapshot even when the rollback point changes.
        let original_overlaps = self.nodes.clone();
        for _ in 0..100 {
            let mut changed = false;
            for i in 0..self.edges.len() {
                let [from, to] = self.edges[i];
                if self.is_tree_member(from) && self.is_tree_member(to) {
                    continue;
                }
                let a = self.center(from);
                let b = self.center(to);
                if (a.x - b.x).abs() < AXIS_ALIGNMENT_TOLERANCE
                    || (a.y - b.y).abs() < AXIS_ALIGNMENT_TOLERANCE
                {
                    continue;
                }
                let delta = self.alignment_delta(from, to);
                let mut best_score = self.alignment_score(work)?;
                let mut best = None;
                for (pivot, fixed, factor) in [(from, to, 1.0), (to, from, -1.0)] {
                    let moving = if self.compound.is_some() {
                        self.connected_nodes(pivot, &[fixed], work)?
                    } else {
                        self.component_excluding(pivot, &[fixed], self.tree_members, work)?
                    };
                    if moving.is_empty() {
                        continue;
                    }
                    let delta = Point {
                        x: delta.x * factor,
                        y: delta.y * factor,
                    };
                    if let Some((score, attempt)) =
                        self.try_align([from, to], &moving, delta, &original_overlaps, work)?
                        && precision_compare(score, best_score).is_lt()
                    {
                        best_score = score;
                        best = Some((moving, attempt));
                    }
                }
                if let Some((moving, attempt)) = best {
                    self.translate(&moving, attempt);
                    self.wrap_containers();
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        Ok(())
    }

    fn alignment_score(&mut self, work: &mut Work) -> Result<f64, Error> {
        let score = self.score(work)?;
        let Some(compound) = &self.compound else {
            return Ok(score);
        };
        let frames: Vec<_> = compound
            .topology
            .container_order()
            .into_iter()
            .filter_map(|i| i.checked_sub(1))
            .collect();
        let mut penalty = 0.0;
        for (i, &frame) in frames.iter().enumerate() {
            for &other in &frames[i + 1..] {
                if compound.graph.nodes[frame].parent == compound.graph.nodes[other].parent {
                    let (first, second) = (&self.nodes[frame], &self.nodes[other]);
                    if first.width == second.width
                        && first.height == second.height
                        && first.x != second.x
                        && first.y != second.y
                    {
                        // Go caches this weight on its first use, including a
                        // trial alignment. Gap normalization resets only TurnCost.
                        let cost = if let Some(cost) = self.non_center_port_cost {
                            cost
                        } else {
                            let cost = self.container_alignment_weight(work)?;
                            self.non_center_port_cost = Some(cost);
                            cost
                        };
                        penalty += cost;
                    }
                }
            }
        }
        Ok(score + penalty)
    }

    fn container_alignment_weight(&self, work: &mut Work) -> Result<f64, Error> {
        const CENTER_PORT_MULTIPLIER: f64 = 0.04287499999999999;
        let Some(compound) = &self.compound else {
            return Err(Error::InvalidGraph);
        };
        if self.edges.is_empty() {
            return Ok(0.0);
        }
        work.add(self.edges.len() + self.nodes.len())?;
        let mut max_length = CONNECTED_NODE_GAP;
        for &[source, target] in &self.edges {
            max_length = max_length.max(
                Bounds::from(&self.nodes[source]).distance_to(Bounds::from(&self.nodes[target])),
            );
        }
        let minimum = self
            .nodes
            .iter()
            .zip(&compound.graph.nodes)
            .filter(|(_, node)| node.children.is_empty())
            .map(|(body, _)| body.width.min(body.height))
            .fold(f64::INFINITY, f64::min);
        let edge_count = u32::try_from(self.edges.len()).map_err(|_| Error::WorkLimit)?;
        let mut cost = CENTER_PORT_MULTIPLIER * f64::from(edge_count) * max_length;
        if minimum.is_finite() {
            cost = cost.max(minimum / 3.0);
        }
        Ok(cost)
    }

    fn alignment_delta(&self, from: usize, to: usize) -> Point {
        let a = self.center(from);
        let b = self.center(to);
        let mut delta = Point {
            x: (b.x - a.x).round(),
            y: (b.y - a.y).round(),
        };
        match self.orientation(from, to) {
            Some(-2 | 2) => delta.x = 0.0,
            Some(0 | 4) => delta.y = 0.0,
            _ => {
                let a = &self.nodes[from];
                let b = &self.nodes[to];
                let axis_gap = |axis| {
                    (start(axis, a) - end(axis, b))
                        .max(start(axis, b) - end(axis, a))
                        .max(0.0)
                };
                if axis_gap(Axis::Horizontal) < CONNECTED_NODE_GAP {
                    delta.y = 0.0;
                }
                if axis_gap(Axis::Vertical) < CONNECTED_NODE_GAP {
                    delta.x = 0.0;
                }
            }
        }
        delta
    }

    fn try_align(
        &mut self,
        edge: [usize; 2],
        moving: &[usize],
        delta: Point,
        original_overlaps: &[NodeGeometry],
        work: &mut Work,
    ) -> Result<Option<(f64, Point)>, Error> {
        let before = self.nodes.clone();
        let mut best: Option<(f64, Point)> = None;
        for attempt in [Point { x: 0.0, y: delta.y }, Point { x: delta.x, y: 0.0 }] {
            if attempt.x == 0.0 && attempt.y == 0.0 {
                continue;
            }
            self.translate(moving, attempt);
            let result = if self.edge_is_blocked(edge) {
                Ok(None)
            } else {
                self.wrap_containers();
                self.validate_move(original_overlaps, moving, work)
                    .and_then(|valid| {
                        if !valid {
                            return Ok(None);
                        }
                        self.alignment_score(work).map(Some)
                    })
            };
            self.nodes.clone_from(&before);
            if let Some(score) = result?
                && best.is_none_or(|(previous, _)| !precision_compare(score, previous).is_gt())
            {
                best = Some((score, attempt));
            }
        }
        Ok(best)
    }

    fn edge_is_blocked(&self, [first, second]: [usize; 2]) -> bool {
        let from = self.center(first);
        let to = self.center(second);
        self.nodes.iter().enumerate().any(|(index, node)| {
            index != first
                && index != second
                && !self.compound.as_ref().is_some_and(|compound| {
                    compound.is_enclosing_pair(index, first)
                        || compound.is_enclosing_pair(index, second)
                })
                && Bounds::from(node).blocks(from, to)
        })
    }

    pub(super) fn balance_symmetry(&mut self, work: &mut Work) -> Result<(), Error> {
        for &node in self.order {
            if self.is_tree_sentinel(node)
                || self.is_cluster_vessel(node)
                || self
                    .compound
                    .as_ref()
                    .is_some_and(|compound| !compound.graph.nodes[node].children.is_empty())
            {
                continue;
            }
            let mut adjacent = Vec::new();
            let links = &self.adjacency[node];
            if links.len() < 2
                || links.windows(2).any(|pair| {
                    sides(self.orientation(node, pair[0])) & sides(self.orientation(node, pair[1]))
                        == 0
                })
            {
                continue;
            }
            for &index in links {
                if !adjacent.contains(&index) {
                    adjacent.push(index);
                }
            }
            if adjacent.len() < 2 {
                continue;
            }
            let max_area = adjacent
                .iter()
                .map(|&index| self.nodes[index].width * self.nodes[index].height)
                .fold(0.0, f64::max);
            if adjacent
                .iter()
                .any(|&index| self.nodes[index].width * self.nodes[index].height < 0.5 * max_area)
            {
                continue;
            }
            if self.axis_score(&adjacent) != 1.0 && !self.share_center_axis(&adjacent) {
                continue;
            }

            let orientation = self.orientation(adjacent[0], adjacent[1]);
            let vertical = matches!(orientation, Some(0 | 4));
            let axis = if vertical {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            let min = adjacent
                .iter()
                .map(|&index| match axis {
                    Axis::Horizontal => self.nodes[index].x - self.loops[index].left,
                    Axis::Vertical => self.nodes[index].y - self.loops[index].top,
                })
                .fold(f64::INFINITY, f64::min);
            let max = adjacent
                .iter()
                .map(|&index| match axis {
                    Axis::Horizontal => {
                        end(axis, &self.nodes[index]).round() + self.loops[index].right
                    }
                    Axis::Vertical => {
                        end(axis, &self.nodes[index]).round() + self.loops[index].bottom
                    }
                })
                .fold(f64::NEG_INFINITY, f64::max);
            let center = min + (max - min) / 2.0;
            let own = self.center(node);
            let delta = if vertical {
                Point {
                    x: 0.0,
                    y: (center - own.y).floor(),
                }
            } else {
                Point {
                    x: (center - own.x).floor(),
                    y: 0.0,
                }
            };
            let before = self.nodes.clone();
            self.translate_subtrees(&[node], delta);
            self.wrap_containers();
            if !self.validate_move(&before, &[node], work)? {
                self.nodes = before;
            }
        }
        Ok(())
    }

    fn share_center_axis(&self, adjacent: &[usize]) -> bool {
        let first = self.center(adjacent[0]);
        let same_x = adjacent
            .iter()
            .all(|&index| self.center(index).x == first.x);
        let same_y = adjacent
            .iter()
            .all(|&index| self.center(index).y == first.y);
        same_x != same_y
    }

    pub(super) fn axis_score(&self, adjacent: &[usize]) -> f64 {
        if let [a, b] = adjacent {
            return f64::from(
                !self
                    .orientation(*a, *b)
                    .is_some_and(|angle| angle.abs() % 2 == 1),
            );
        }
        for along in [Axis::Horizontal, Axis::Vertical] {
            let across = along.opposite();
            let size = |body: &NodeGeometry| match across {
                Axis::Horizontal => body.width,
                Axis::Vertical => body.height,
            };
            let largest = adjacent
                .iter()
                .copied()
                .reduce(|old, index| {
                    if size(&self.nodes[index]) > size(&self.nodes[old]) {
                        index
                    } else {
                        old
                    }
                })
                .expect("has adjacent boxes");
            let neighbors = || adjacent.iter().copied().filter(|&index| index != largest);
            let is_aligned = |index| match along {
                Axis::Horizontal => matches!(self.orientation(index, largest), Some(-2 | 2)),
                Axis::Vertical => matches!(self.orientation(index, largest), Some(0 | 4)),
            };
            if !neighbors().all(is_aligned) {
                continue;
            }
            let anchor = &self.nodes[largest];
            let score = neighbors()
                .map(|index| {
                    let body = &self.nodes[index];
                    let mut node_score = 0.0;
                    for fraction in [0.25, 0.5, 0.75] {
                        let position = start(across, anchor) + fraction * size(anchor);
                        if start(across, body) <= position && position <= end(across, body) {
                            node_score += 0.33;
                        }
                    }
                    if size(body) < 0.25 * size(anchor) {
                        node_score *= 3.0;
                    } else if size(body) < 0.75 * size(anchor) {
                        node_score *= 2.0;
                    }
                    if node_score == 0.99 { 1.0 } else { node_score }
                })
                .sum::<f64>();
            let count = u32::try_from(adjacent.len() - 1).expect("validated node count");
            return (score / f64::from(count)).max(0.33);
        }
        0.0
    }
}

fn sides(orientation: Option<i32>) -> u8 {
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;
    const TOP: u8 = 4;
    const BOTTOM: u8 = 8;
    match orientation {
        Some(0) => TOP,
        Some(1) => TOP | RIGHT,
        Some(2) => RIGHT,
        Some(3) => BOTTOM | RIGHT,
        Some(4) => BOTTOM,
        Some(-3) => BOTTOM | LEFT,
        Some(-2) => LEFT,
        Some(-1) => TOP | LEFT,
        _ => 0,
    }
}
