// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{labeled_lanes,reciprocal_lanes}.go.

use crate::{Error, NodeGeometry, Point};

use super::super::grid::charge_sort;
use super::detours::paint::{MARKER_PITCH, marker_bounds, overlaps, shaft_bounds, supports_marker};
use super::fan_lanes::Face;
use super::shortcut::orthogonal;
use super::{
    OrdinaryEdge, Rectangle, SelectedNodeText, SelectedRouteLabels, SelectedRouteText, step,
};

mod pack;
use pack::LanePacking;

/// Checks the pinned Go admission for selected label-lane refinement on a
/// flat rectangle bundle. The reference also checks this before earlier
/// selected-route stages have mutated the paths.
pub fn can_refine_labeled_lanes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &[Vec<Point>],
    node_text: &[Option<SelectedNodeText>],
    authored: &[SelectedRouteLabels],
) -> bool {
    if nodes.len() != 2
        || node_text.len() != 2
        || !(2..=16).contains(&edges.len())
        || edges.len() != paths.len()
        || edges.len() != authored.len()
        || node_text.iter().flatten().any(|text| text.outside)
    {
        return false;
    }
    let reciprocal =
        edges.len() == 2 && edges[0].owners == [edges[1].owners[1], edges[1].owners[0]];
    edges.iter().zip(paths).all(|(e, p)| {
        let [from, to] = e.owners;
        from < 2
            && to < 2
            && from != to
            && !e.invisible
            && (p.len() == 2 || (reciprocal && p.len() == 4))
            && e.appearance.stroke_width.is_none()
    }) && authored
        .iter()
        .any(|label| label.main || label.endpoints.into_iter().any(|present| present))
}

/// Packs rectangular straight label lanes on the selected drawing, including
/// an optional reciprocal pair. The callback returns the painted label
/// rectangles for every candidate path.
/// # Errors
/// Propagates non-work-limit label positioning errors. Work exhaustion leaves
/// the candidate paths unchanged.
pub fn refine_labeled_lanes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    node_text: &[Option<SelectedNodeText>],
    authored: &[SelectedRouteLabels],
    edge_text: impl Fn(usize, &[Point], &mut usize) -> Result<SelectedRouteText, Error>,
    work: &mut usize,
) -> Result<(), Error> {
    if !can_refine_labeled_lanes(nodes, edges, paths, node_text, authored) {
        return Ok(());
    }
    let trial = Trial {
        nodes,
        edges,
        edge_text,
    };
    match trial.find(paths, work) {
        Ok(Some(result)) => {
            for (index, path) in result {
                paths[index] = path;
            }
            Ok(())
        }
        Ok(None) | Err(Error::WorkLimit) => Ok(()),
        Err(error) => Err(error),
    }
}

struct Trial<'a, F> {
    nodes: &'a [NodeGeometry],
    edges: &'a [OrdinaryEdge],
    edge_text: F,
}

struct Lane<'a> {
    index: usize,
    path: &'a [Point],
    slot: f64,
    labels: Vec<Rectangle>,
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn coordinate(self, point: Point) -> f64 {
        match self {
            Self::X => point.x,
            Self::Y => point.y,
        }
    }

    fn replace(self, mut point: Point, slot: f64) -> Point {
        match self {
            Self::X => point.x = slot,
            Self::Y => point.y = slot,
        }
        point
    }

    fn other(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::X,
        }
    }

    fn span(self, area: Rectangle) -> [f64; 2] {
        let [x, y] = area.limits();
        match self {
            Self::X => x,
            Self::Y => y,
        }
    }
}

type Proposal = Vec<(usize, Vec<Point>)>;

impl<F> Trial<'_, F>
where
    F: Fn(usize, &[Point], &mut usize) -> Result<SelectedRouteText, Error>,
{
    fn find(&self, paths: &[Vec<Point>], work: &mut usize) -> Result<Option<Proposal>, Error> {
        if let Some(bent) = paths.iter().position(|p| p.len() != 2) {
            return self.straighten_reciprocal(paths, bent, work);
        }
        let [a, b] = [paths[0][0], paths[0][1]];
        let axis = if a.x == b.x { Axis::X } else { Axis::Y };
        let flow = axis.other();
        let [start, end] = [flow.coordinate(a), flow.coordinate(b)];
        if start == end {
            return Ok(None);
        }
        let [low, high] = common_span(axis, self.nodes);
        let mut lanes = Vec::with_capacity(paths.len());
        for (index, path) in paths.iter().enumerate() {
            step(work)?;
            let e = &self.edges[index];
            let [a, b] = [path[0], path[1]];
            let [from, to] = e.owners.map(|owner| &self.nodes[owner]);
            let [first, last] = [flow.coordinate(a), flow.coordinate(b)];
            if axis.coordinate(a) != axis.coordinate(b)
                || start.min(end) != first.min(last)
                || start.max(end) != first.max(last)
                || Face::identify(from, a, b).is_none()
                || Face::identify(to, b, a).is_none()
                || !supports_marker(e)
            {
                return Ok(None);
            }
            lanes.push(Lane {
                index,
                path,
                slot: axis.coordinate(a),
                labels: self.boxes(index, path, work)?,
            });
        }
        charge_sort(work, lanes.len())?;
        lanes.sort_by(|a, b| {
            a.slot
                .partial_cmp(&b.slot)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut slots = lanes.iter().map(|lane| lane.slot).collect::<Vec<_>>();
        if self.clear(&lanes, &slots, axis, work)?.is_some() {
            return Ok(None);
        }
        if lanes.len() == 2
            && self.edges[lanes[0].index].owners[0] != self.edges[lanes[1].index].owners[0]
        {
            slots.swap(0, 1);
            if let Some(reassigned) = self.clear(&lanes, &slots, axis, work)? {
                return Ok(Some(reassigned));
            }
        }
        if high <= low {
            return Ok(None);
        }
        let packing = LanePacking::new(&lanes, axis, [low, high], work)?;
        if !packing.fit_smallest_growth(&mut slots, work)? {
            return Ok(None);
        }
        self.clear(&lanes, &slots, axis, work)
    }

    fn straighten_reciprocal(
        &self,
        paths: &[Vec<Point>],
        bent: usize,
        work: &mut usize,
    ) -> Result<Option<Proposal>, Error> {
        let straight = 1 - bent;
        let original = &paths[bent];
        let peer = &paths[straight];
        if !orthogonal(original) || !is_u_shaped(original) || peer.len() != 2 || !orthogonal(peer) {
            return Ok(None);
        }
        if !self.boxes(bent, original, work)?.iter().any(|&caption| {
            self.nodes
                .iter()
                .any(|node| overlaps(caption, Rectangle::from(node)))
        }) {
            return Ok(None);
        }
        let [source, target] = self.edges[straight].owners.map(|owner| &self.nodes[owner]);
        let [a, b] = [peer[0], peer[1]];
        let Some(face) = Face::identify(source, a, b) else {
            return Ok(None);
        };
        if Some(face.opposite()) != Face::identify(target, b, a)
            || self.edges.iter().any(|e| !supports_marker(e))
        {
            return Ok(None);
        }
        let axis = if matches!(face, Face::Top | Face::Bottom) {
            Axis::X
        } else {
            Axis::Y
        };
        let [lo, hi] = common_span(axis, self.nodes);
        let lo = (lo + MARKER_PITCH / 2.0).ceil();
        let hi = (hi - MARKER_PITCH / 2.0).floor();
        if hi - lo < MARKER_PITCH {
            return Ok(None);
        }
        let middle = axis.coordinate(a);
        let reversed = [b, a];
        let lanes = [
            Lane {
                index: straight,
                path: peer,
                slot: middle,
                labels: Vec::new(),
            },
            Lane {
                index: bent,
                path: &reversed,
                slot: middle,
                labels: Vec::new(),
            },
        ];
        let third = ((hi - lo) / 3.0).round();
        for pair in [
            [middle, lo],
            [middle, hi],
            [lo + third, hi - third],
            [hi - third, lo + third],
            [lo, hi],
            [hi, lo],
        ] {
            step(work)?;
            if pair[0].min(pair[1]) < lo
                || pair[0].max(pair[1]) > hi
                || (pair[0] - pair[1]).abs() < MARKER_PITCH
            {
                continue;
            }
            if let Some(moved) = self.clear(&lanes, &pair, axis, work)? {
                return Ok(Some(moved));
            }
        }
        Ok(None)
    }

    fn clear(
        &self,
        lanes: &[Lane<'_>],
        slots: &[f64],
        axis: Axis,
        work: &mut usize,
    ) -> Result<Option<Proposal>, Error> {
        let mut result = Vec::with_capacity(lanes.len());
        let mut labels = Vec::new();
        let mut ink = Vec::new();
        for (lane, &slot) in lanes.iter().zip(slots) {
            step(work)?;
            let path: Vec<_> = lane
                .path
                .iter()
                .map(|&point| axis.replace(point, slot))
                .collect();
            for label in self.boxes(lane.index, &path, work)? {
                labels.push((lane.index, label));
            }
            ink.push((lane.index, shaft_bounds(&path)));
            for marker in marker_bounds(&self.edges[lane.index], &path)
                .into_iter()
                .flatten()
            {
                ink.push((lane.index, marker));
            }
            result.push((lane.index, path));
        }
        for (index, &(owner, label)) in labels.iter().enumerate() {
            step(work)?;
            for &(_, other) in &labels[..index] {
                step(work)?;
                if overlaps(label, other) {
                    return Ok(None);
                }
            }
            for &(other, wire) in &ink {
                step(work)?;
                if owner != other && overlaps(label, wire) {
                    return Ok(None);
                }
            }
            for node in self.nodes {
                step(work)?;
                if overlaps(label, Rectangle::from(node)) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(result))
    }

    fn boxes(
        &self,
        index: usize,
        path: &[Point],
        work: &mut usize,
    ) -> Result<Vec<Rectangle>, Error> {
        let selected = (self.edge_text)(index, path, work)?;
        Ok(selected
            .main
            .into_iter()
            .chain(selected.endpoints.into_iter().flatten())
            .collect())
    }
}

fn common_span(axis: Axis, nodes: &[NodeGeometry]) -> [f64; 2] {
    let [[first_lo, first_hi], [second_lo, second_hi]] =
        [0, 1].map(|node| axis.span(Rectangle::from(&nodes[node])));
    [first_lo.max(second_lo), first_hi.min(second_hi)]
}

fn is_u_shaped(points: &[Point]) -> bool {
    if points.len() != 4 {
        return false;
    }
    let axis = if points[0].x == points[1].x {
        Axis::Y
    } else {
        Axis::X
    };
    let difference = |i, j| axis.coordinate(points[i]) - axis.coordinate(points[j]);
    (difference(0, 1) > 0.0) == (difference(3, 2) > 0.0)
}

#[cfg(test)]
mod tests;
