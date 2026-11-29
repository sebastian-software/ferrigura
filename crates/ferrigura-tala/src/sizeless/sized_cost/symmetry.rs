// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placementcost/symmetry.go.

use super::{Bounds, EdgeCost, ScoreWork, ScoringChecks, obstruction::ObstructionBounds};
use crate::{Error, NodeGeometry, Point};

#[cfg(test)]
mod tests;

const MAX_NEIGHBOR_DISTANCE: f64 = 1200.0;
const CHECK_INTERVAL: usize = 64;

impl EdgeCost {
    pub(in super::super) fn symmetry(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut impl ScoreWork,
    ) -> Result<f64, Error> {
        self.symmetry_with_checks(node, nodes, work, ScoringChecks(None))
    }

    pub(in crate::sizeless) fn symmetry_with_checks(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut impl ScoreWork,
        checks: ScoringChecks<'_>,
    ) -> Result<f64, Error> {
        self.symmetry_for_graph_score(node, nodes, work, checks, true)
    }

    pub(in crate::sizeless) fn symmetry_for_graph_score(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut impl ScoreWork,
        checks: ScoringChecks<'_>,
        restore_children: bool,
    ) -> Result<f64, Error> {
        let scan = PairScan::with_checks(self.cell_size, checks);
        if let Some(frames) = &self.frames {
            frames.symmetry(node, nodes, scan, restore_children, work)
        } else {
            self.symmetry_inner(node, nodes, true, scan, work)
        }
    }

    fn symmetry_inner(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        check_neighbors: bool,
        scan: PairScan<'_>,
        work: &mut impl ScoreWork,
    ) -> Result<f64, Error> {
        scan.check()?;
        let center = Bounds::from(&nodes[node]);
        let mut neighbors = Vec::new();
        let mut seen = vec![false; nodes.len()];
        work.charge(self.adjacency[node].len())?;
        for (slot, edge) in self.adjacency[node].iter().enumerate() {
            scan.at(slot)?;
            let index = edge.neighbor;
            if !seen[index] {
                neighbors.push(index);
                seen[index] = true;
            }
        }
        filter_close_neighbors(&mut neighbors, scan, |index| {
            center.distance_to(Bounds::from(&nodes[index])) <= MAX_NEIGHBOR_DISTANCE
        })?;
        let mut matched = vec![false; neighbors.len()];
        let mut score = self.flat_pairs(node, &neighbors, nodes, &mut matched, scan, work)?;
        if check_neighbors {
            for (slot, (&neighbor, matched)) in neighbors.iter().zip(matched).enumerate() {
                scan.at(slot)?;
                if !matched {
                    score += self.symmetry_inner(neighbor, nodes, false, scan, work)?;
                }
            }
        }
        if neighbors.is_empty() {
            return Ok(0.0);
        }
        scan.check()?;
        let count = u32::try_from(neighbors.len()).map_err(|_| Error::WorkLimit)?;
        Ok(score / f64::from(count))
    }

    fn flat_pairs(
        &self,
        node: usize,
        neighbors: &[usize],
        nodes: &[NodeGeometry],
        matched: &mut [bool],
        scan: PairScan<'_>,
        work: &mut impl ScoreWork,
    ) -> Result<f64, Error> {
        let body = |id: usize| {
            let n = &nodes[id];
            SymmetryBody::new(None, Point { x: n.x, y: n.y }, n.width, n.height)
        };
        symmetry_pairs(
            node,
            neighbors,
            matched,
            scan,
            body,
            work,
            |ids, bodies, work| {
                let rays = SymmetryRays::new(bodies);
                work.charge(nodes.len())?;
                rays.obstructed(
                    [&self.obstacle_order, &[]],
                    |id| Ok(Some(Bounds::from(&nodes[id]))),
                    |id| !ids.contains(&id),
                    || scan.check(),
                )
            },
        )
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(in super::super) fn edge_length_term(&self, node: usize, edge: f64, symmetry: f64) -> f64 {
        let count = u32::try_from(self.adjacency[node].len()).expect("validated edge count");
        let credit = symmetry * self.cell_size;
        // The pinned Go arm64 compiler contracts the final multiply/subtract.
        if cfg!(target_arch = "aarch64") {
            (-credit).mul_add(f64::from(count), edge)
        } else {
            edge - credit * f64::from(count)
        }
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
    pub(super) restored_children: bool,
    cell: f64,
    checkpoint: Option<&'a dyn Fn() -> Result<(), Error>>,
}

impl PairScan<'_> {
    pub(super) fn with_checks(cell: f64, checks: ScoringChecks<'_>) -> PairScan<'_> {
        PairScan {
            restored_children: true,
            cell,
            checkpoint: checks.0,
        }
    }

    pub(super) fn check(self) -> Result<(), Error> {
        self.checkpoint.map_or(Ok(()), |check| check())
    }

    pub(super) fn at(self, index: usize) -> Result<(), Error> {
        if index.is_multiple_of(CHECK_INTERVAL) {
            self.check()?;
        }
        Ok(())
    }
}

pub(super) fn filter_close_neighbors<T: Copy>(
    neighbors: &mut Vec<T>,
    scan: PairScan<'_>,
    close: impl Fn(T) -> bool,
) -> Result<(), Error> {
    let mut slot = 0;
    while slot < neighbors.len() {
        scan.at(slot)?;
        if close(neighbors[slot]) {
            slot += 1;
        } else {
            neighbors.remove(slot);
        }
    }
    Ok(())
}

pub(super) fn symmetry_pairs<N: Copy + Eq, W: ScoreWork>(
    node: N,
    neighbors: &[N],
    matched: &mut [bool],
    scan: PairScan<'_>,
    body: impl Fn(N) -> SymmetryBody<N>,
    work: &mut W,
    mut obstructed: impl FnMut([N; 3], [SymmetryBody<N>; 3], &mut W) -> Result<bool, Error>,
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
            work.charge(1)?;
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
