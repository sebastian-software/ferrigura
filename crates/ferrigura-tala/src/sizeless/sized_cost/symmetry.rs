// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placementcost/symmetry.go.

use super::{Bounds, EdgeCost, obstruction::ObstructionBounds};
use crate::{Error, NodeGeometry, Point};

#[cfg(test)]
mod tests;

use super::super::Work;

const MAX_NEIGHBOR_DISTANCE: f64 = 1200.0;
const CHECK_INTERVAL: usize = 64;

impl EdgeCost {
    pub(in super::super) fn symmetry(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut Work,
    ) -> Result<f64, Error> {
        if let Some(frames) = &self.frames {
            frames.symmetry(node, nodes, self.cell_size, work)
        } else {
            self.symmetry_inner(node, nodes, true, work)
        }
    }

    fn symmetry_inner(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        check_neighbors: bool,
        work: &mut Work,
    ) -> Result<f64, Error> {
        let center = Bounds::from(&nodes[node]);
        let mut neighbors = Vec::new();
        let mut seen = vec![false; nodes.len()];
        work.add(self.adjacency[node].len())?;
        for edge in &self.adjacency[node] {
            let index = edge.neighbor;
            if !seen[index]
                && center.distance_to(Bounds::from(&nodes[index])) <= MAX_NEIGHBOR_DISTANCE
            {
                neighbors.push(index);
                seen[index] = true;
            }
        }
        if neighbors.is_empty() {
            return Ok(0.0);
        }
        let mut matched = vec![false; neighbors.len()];
        let mut score = self.flat_pairs(node, &neighbors, nodes, &mut matched, work)?;
        if check_neighbors {
            for (&neighbor, matched) in neighbors.iter().zip(matched) {
                if !matched {
                    score += self.symmetry_inner(neighbor, nodes, false, work)?;
                }
            }
        }
        let count = u32::try_from(neighbors.len()).map_err(|_| Error::WorkLimit)?;
        Ok(score / f64::from(count))
    }

    fn flat_pairs(
        &self,
        node: usize,
        neighbors: &[usize],
        nodes: &[NodeGeometry],
        matched: &mut [bool],
        work: &mut Work,
    ) -> Result<f64, Error> {
        let body = |id: usize| {
            let n = &nodes[id];
            SymmetryBody::new(None, Point { x: n.x, y: n.y }, n.width, n.height)
        };
        let scan = PairScan::new(self.cell_size);
        symmetry_pairs(
            node,
            neighbors,
            matched,
            scan,
            body,
            work,
            |ids, bodies, work| {
                let rays = SymmetryRays::new(bodies);
                work.add(nodes.len())?;
                rays.obstructed(
                    [&self.obstacle_order, &[]],
                    |id| Ok(Some(Bounds::from(&nodes[id]))),
                    |id| !ids.contains(&id),
                    || scan.check(),
                )
            },
        )
    }

    pub(in super::super) fn global_symmetry_credit(&self, node: usize, symmetry: f64) -> f64 {
        let count = u32::try_from(self.adjacency[node].len()).expect("validated edge count");
        symmetry * self.cell_size * f64::from(count)
    }

    pub(in super::super) fn symmetry_cost(&self, node: usize) -> f64 {
        let count = u32::try_from(self.adjacency[node].len()).expect("validated edge count");
        self.cell_size * f64::from(count)
    }
}

#[derive(Clone, Copy)]
pub(super) struct SymmetryBody<N> {
    pub(super) parent: Option<N>,
    bounds: Bounds,
    center: Point,
    area: f64,
}

impl<N> SymmetryBody<N> {
    pub(super) fn new(parent: Option<N>, origin: Point, width: f64, height: f64) -> Self {
        Self {
            parent,
            bounds: Bounds::rectangle(origin, width, height),
            center: Point {
                x: origin.x + width / 2.0,
                y: origin.y + height / 2.0,
            },
            area: width * height,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PairScan<'a> {
    cell: f64,
    checkpoint: Option<&'a dyn Fn() -> Result<(), Error>>,
}

impl PairScan<'_> {
    pub(super) fn new(cell: f64) -> Self {
        Self {
            cell,
            checkpoint: None,
        }
    }

    pub(super) fn check(self) -> Result<(), Error> {
        self.checkpoint.map_or(Ok(()), |check| check())
    }

    fn at(self, index: usize) -> Result<(), Error> {
        if index.is_multiple_of(CHECK_INTERVAL) {
            self.check()?;
        }
        Ok(())
    }
}

pub(super) fn symmetry_pairs<N: Copy + Eq>(
    node: N,
    neighbors: &[N],
    matched: &mut [bool],
    scan: PairScan<'_>,
    body: impl Fn(N) -> SymmetryBody<N>,
    work: &mut Work,
    mut obstructed: impl FnMut([N; 3], [SymmetryBody<N>; 3], &mut Work) -> Result<bool, Error>,
) -> Result<f64, Error> {
    scan.check()?;
    if neighbors.len() < 2 {
        return Ok(0.0);
    }
    matched.fill(false);
    let center = body(node);
    let mut score = 0.0;
    for (slot, &first) in neighbors.iter().enumerate() {
        scan.at(slot)?;
        if matched[slot] {
            continue;
        }
        let a = body(first);
        let mut best = None;
        let mut best_score = 0.0;
        for (other, &second) in neighbors.iter().enumerate().skip(slot + 1) {
            scan.at(other - slot - 1)?;
            work.add(1)?;
            if matched[other] {
                continue;
            }
            let b = body(second);
            if a.parent != b.parent || a.area > 2.0 * b.area || b.area > 2.0 * a.area {
                continue;
            }
            let aligned = if mirrored(center.center.x, a.bounds, b.bounds, scan.cell) {
                overlaps_y(center.bounds, a.bounds) && overlaps_y(center.bounds, b.bounds)
            } else if mirrored(
                center.center.y,
                a.bounds.transposed(),
                b.bounds.transposed(),
                scan.cell,
            ) {
                let c = center.bounds.transposed();
                overlaps_y(c, a.bounds.transposed()) && overlaps_y(c, b.bounds.transposed())
            } else {
                continue;
            };
            if obstructed([node, first, second], [center, a, b], work)? {
                continue;
            }
            let value = if aligned { 2.0 } else { 0.5 };
            if value > best_score {
                best = Some(other);
                best_score = value;
                if aligned {
                    break;
                }
            }
        }
        if let Some(other) = best {
            matched[slot] = true;
            matched[other] = true;
            score += best_score;
        }
    }
    scan.check()?;
    Ok(score)
}

pub(super) struct SymmetryRays {
    envelope: ObstructionBounds,
    points: [Point; 3],
}

impl SymmetryRays {
    pub(super) fn new<N: Copy>(bodies: [SymmetryBody<N>; 3]) -> Self {
        let [center, a, b] = bodies.map(|body| ObstructionBounds::new(Some(body.bounds)));
        Self {
            envelope: center.including(a).including(b),
            points: bodies.map(|body| body.center),
        }
    }

    pub(super) fn obstructed<N: Copy, E>(
        &self,
        siblings: [&[N]; 2],
        mut bounds: impl FnMut(N) -> Result<Option<Bounds>, E>,
        eligible: impl Fn(N) -> bool,
        mut check: impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        let [center, a, b] = self.points;
        for group in siblings {
            for (index, &node) in group.iter().enumerate() {
                // The Go scan starts a new cancellation interval for each sibling list.
                if index.is_multiple_of(CHECK_INTERVAL) {
                    check()?;
                }
                let Some(body) = bounds(node)? else { continue };
                if self.envelope.excludes(Some(body)) || !eligible(node) {
                    continue;
                }
                if body.blocks(center, a) || body.blocks(center, b) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

fn overlaps_y(first: Bounds, second: Bounds) -> bool {
    first.top <= second.bottom && first.bottom >= second.top
}

fn mirrored(axis: f64, first: Bounds, second: Bounds, tolerance: f64) -> bool {
    if first.left == second.left {
        return false;
    }
    let (left, right) = if first.left < second.left {
        (first, second)
    } else {
        (second, first)
    };
    left.right < axis
        && right.left > axis
        && ((right.left - axis) - (axis - left.right)).abs() <= tolerance
        && ((first.top + first.bottom) / 2.0 - (second.top + second.bottom) / 2.0).abs()
            <= tolerance
}
