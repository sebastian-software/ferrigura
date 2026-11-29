// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/hierarchy_fan_clearance.go.

use crate::{Error, Point};

use super::super::super::grid::{charge, charge_sort};
use super::super::OrdinaryEdge;
use super::super::detours::paint::{CORNER_RADIUS, marker_bounds, overlaps};
use super::super::fan_lanes::Face;
use super::{
    EPSILON, HierarchyRoutes, INPUT_LIMIT, MARKER_PITCH, PaintObstacles, Rectangle, length, step,
    unmarked,
};

#[cfg(any(test, feature = "oracle-probes"))]
const POINT_LIMIT: usize = 1024;

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) fn refine_hierarchy_fan_ports(
    input: HierarchyRoutes<'_>,
    paths: &mut [Vec<Point>],
    label_boxes: &[Rectangle],
    work: &mut usize,
) -> Result<(), Error> {
    match refine(input, paths, label_boxes, work) {
        Err(Error::WorkLimit) => Ok(()),
        result => result,
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
fn refine(
    input: HierarchyRoutes<'_>,
    paths: &mut [Vec<Point>],
    label_boxes: &[Rectangle],
    work: &mut usize,
) -> Result<(), Error> {
    let nodes = input.obstacles.nodes;
    let edges = input.obstacles.edges;
    if nodes.len() > INPUT_LIMIT
        || edges.len() > INPUT_LIMIT
        || paths.iter().map(Vec::len).sum::<usize>() > POINT_LIMIT
    {
        return Ok(());
    }
    if !input.valid_inventory(paths) {
        return Err(Error::InvalidGraph);
    }
    if !input
        .nodes
        .iter()
        .zip(input.incident)
        .any(|(node, incident)| node.group.is_some() && incident.len() >= 2)
        || !closed_incidence(input, work)?
    {
        return Ok(());
    }
    let Some(paint) = PaintObstacles::new(nodes, edges, paths, label_boxes, work)? else {
        return Ok(());
    };
    let fan = Fan { input, paint };
    let mut staged = paths.to_vec();
    for (owner, node) in input.nodes.iter().enumerate() {
        if !node.automatic_port || input.incident[owner].len() < 2 {
            continue;
        }
        for face in [Face::Top, Face::Right, Face::Bottom, Face::Left] {
            fan.refine_face(owner, face, &mut staged, work)?;
        }
    }
    for index in 0..edges.len() {
        fan.slide_straight_lane(index, &mut staged, work)?;
    }
    paths.clone_from_slice(&staged);
    Ok(())
}

#[cfg(any(test, feature = "oracle-probes"))]
fn closed_incidence(input: HierarchyRoutes<'_>, work: &mut usize) -> Result<bool, Error> {
    let edges = input.obstacles.edges;
    let mut seen = vec![[false; 2]; edges.len()];
    for (owner, incident) in input.incident.iter().enumerate() {
        for &slot in incident {
            step(work)?;
            let end = endpoint(&edges[slot], owner);
            if std::mem::replace(&mut seen[slot][end], true) {
                return Ok(false);
            }
        }
    }
    Ok(seen.iter().all(|endpoints| *endpoints == [true; 2]))
}

#[cfg(any(test, feature = "oracle-probes"))]
struct Fan<'a> {
    input: HierarchyRoutes<'a>,
    paint: PaintObstacles<'a>,
}

#[cfg(any(test, feature = "oracle-probes"))]
struct Lane {
    edge: usize,
    end_slot: usize,
    tip: Point,
    elbow: Point,
    outer: Point,
    positive: bool,
    distance: f64,
}

impl Fan<'_> {
    #[cfg(any(test, feature = "oracle-probes"))]
    fn refine_face(
        &self,
        owner: usize,
        face: Face,
        paths: &mut [Vec<Point>],
        work: &mut usize,
    ) -> Result<(), Error> {
        let body = &self.paint.nodes[owner];
        let mut lanes: Vec<Lane> = Vec::new();
        let mut slots = Vec::new();
        for &index in &self.input.incident[owner] {
            step(work)?;
            let edge = &self.paint.edges[index];
            let path = &paths[index];
            let end_slot = endpoint(edge, owner);
            let [tip, next] = approach(path, end_slot);
            if Face::identify(body, tip, next) != Some(face) {
                continue;
            }
            if !self.input.free_edge(index) || path.len() != 3 {
                return Ok(());
            }
            let outer = path[2 * (1 - end_slot)];
            let t = face.tangent(tip);
            let u = face.tangent(outer);
            if u == t || face.normal(outer) != face.normal(next) {
                return Ok(());
            }
            if let Some(first) = lanes.first() {
                let initial = &self.paint.edges[first.edge];
                if edge.arrowheads[end_slot] != initial.arrowheads[first.end_slot]
                    || edge.appearance != initial.appearance
                {
                    return Ok(());
                }
            }
            lanes.push(Lane {
                edge: index,
                end_slot,
                tip,
                elbow: next,
                outer,
                positive: u > t,
                distance: length(&[tip, next]),
            });
            slots.push(t);
        }
        if lanes.len() < 2 {
            return Ok(());
        }
        charge_sort(work, slots.len())?;
        slots.sort_unstable_by(f64::total_cmp);
        let repeated = slots.windows(2).any(|pair| pair[0] == pair[1]);
        charge_sort(work, lanes.len())?;
        lanes.sort_by(|a, b| {
            a.positive.cmp(&b.positive).then_with(|| {
                if a.positive {
                    b.distance.total_cmp(&a.distance)
                } else {
                    a.distance.total_cmp(&b.distance)
                }
            })
        });
        if lanes.windows(2).any(|pair| {
            pair[0].positive == pair[1].positive && pair[0].distance == pair[1].distance
        }) {
            return Ok(());
        }
        let original: Vec<_> = lanes.iter().map(|lane| face.tangent(lane.tip)).collect();
        let marked = !unmarked(&self.paint.edges[lanes[0].edge].arrowheads[lanes[0].end_slot]);
        let mut candidates = vec![slots];
        let [lo, hi] = face.span(body);
        let gap = if marked {
            MARKER_PITCH
        } else {
            MARKER_PITCH / 2.0
        };
        let width = (lanes.len() - 1) as f64 * gap;
        if repeated && width + MARKER_PITCH <= hi - lo {
            let start = if lanes[0].positive {
                hi - MARKER_PITCH / 2.0 - width
            } else if !lanes[lanes.len() - 1].positive {
                lo + MARKER_PITCH / 2.0
            } else {
                lo + (hi - lo - width) / 2.0
            };
            candidates.push((0..lanes.len()).map(|i| start + i as f64 * gap).collect());
        }
        for slots in candidates.into_iter().rev() {
            if slots != original
                && self.fan_strip_clear(paths, owner, face, &lanes, &slots, work)?
            {
                for (lane, slot) in lanes.iter().zip(slots) {
                    let path = &mut paths[lane.edge];
                    path[2 * lane.end_slot] = face.point(slot, face.normal(lane.tip));
                    path[1] = face.point(slot, face.normal(lane.elbow));
                }
                break;
            }
        }
        Ok(())
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    fn fan_strip_clear(
        &self,
        paths: &[Vec<Point>],
        owner: usize,
        face: Face,
        lanes: &[Lane],
        slots: &[f64],
        work: &mut usize,
    ) -> Result<bool, Error> {
        charge(work, lanes.len() * lanes.len())?;
        let mut tangent = [f64::INFINITY, f64::NEG_INFINITY];
        let mut normal = tangent;
        let mut delta = 0.0;
        let mut before_shared = 0.0;
        let mut after_shared = 0.0;
        let marked = !unmarked(&self.paint.edges[lanes[0].edge].arrowheads[lanes[0].end_slot]);
        for (i, (lane, &slot)) in lanes.iter().zip(slots).enumerate() {
            let t = face.tangent(lane.tip);
            let end = face.tangent(lane.outer);
            let before = (end - t).abs();
            let after = (end - slot).abs();
            let far_arrow = &self.paint.edges[lane.edge].arrowheads[1 - lane.end_slot];
            if lane.distance < CORNER_RADIUS
                || before.min(after) < 2.0 * CORNER_RADIUS
                || marked && lane.distance < MARKER_PITCH
                || (end - slot) * (end - t) <= 0.0
                || !unmarked(far_arrow) && after < MARKER_PITCH.min(before)
            {
                return Ok(false);
            }
            for (prev, &prev_slot) in lanes[..i].iter().zip(&slots[..i]) {
                let sharing = prev.distance.min(lane.distance);
                if face.tangent(prev.tip) == t {
                    before_shared += sharing;
                }
                if prev_slot == slot {
                    after_shared += sharing;
                }
            }
            delta += after - before;
            tangent = [tangent[0].min(t).min(slot), tangent[1].max(t).max(slot)];
            let (near, far) = (face.normal(lane.tip), face.normal(lane.elbow));
            normal = [normal[0].min(near).min(far), normal[1].max(near).max(far)];
        }
        if delta > EPSILON || after_shared > before_shared + EPSILON {
            return Ok(false);
        }
        let padding = CORNER_RADIUS + 1.0;
        let strip = strip(face, [tangent[0] - padding, tangent[1] + padding], normal);
        let moving: Vec<_> = lanes.iter().map(|lane| lane.edge).collect();
        if lanes.iter().any(|lane| {
            marker_bounds(&self.paint.edges[lane.edge], &paths[lane.edge])[1 - lane.end_slot]
                .is_some_and(|marker| overlaps(marker, strip))
        }) {
            return Ok(false);
        }
        self.paint.hierarchy_strip_is_clear(
            paths,
            strip,
            [owner; 2],
            &moving,
            self.input.obstacles,
            work,
        )
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    fn slide_straight_lane(
        &self,
        index: usize,
        paths: &mut [Vec<Point>],
        work: &mut usize,
    ) -> Result<(), Error> {
        let &[p, q] = paths[index].as_slice() else {
            return Ok(());
        };
        let edge = &self.paint.edges[index];
        let [from, to] = edge.owners;
        if !self.input.free_edge(index)
            || !self.input.nodes[from].automatic_port
            || !self.input.nodes[to].automatic_port
            || unmarked(&edge.arrowheads[1])
            || self.input.incident[to].len() < 2
        {
            return Ok(());
        }
        let from_body = &self.paint.nodes[from];
        let to_body = &self.paint.nodes[to];
        let Some(face) = Face::identify(from_body, p, q) else {
            return Ok(());
        };
        if Face::identify(to_body, q, p) != Some(face.opposite()) {
            return Ok(());
        }
        let [lo, hi] = face.span(from_body);
        let [l, h] = face.span(to_body);
        let (lo, hi) = (lo.max(l), hi.min(h));
        if hi - lo < MARKER_PITCH {
            return Ok(());
        }
        let mut slots = vec![lo, hi];
        let mut shared = false;
        for (owner, body, side) in [(from, from_body, face), (to, to_body, face.opposite())] {
            for &other in &self.input.incident[owner] {
                step(work)?;
                if other == index {
                    continue;
                }
                let edge = &self.paint.edges[other];
                let end = endpoint(edge, owner);
                let [a, b] = approach(&paths[other], end);
                if Face::identify(body, a, b) != Some(side) {
                    continue;
                }
                let t = side.tangent(a);
                if t > lo && t < hi {
                    slots.push(t);
                }
                shared |= owner == to && a == q && !unmarked(&edge.arrowheads[end]);
            }
        }
        if !shared {
            return Ok(());
        }
        charge_sort(work, slots.len())?;
        slots.sort_unstable_by(f64::total_cmp);
        for gap in slots
            .windows(2)
            .filter(|range| range[1] - range[0] >= 2.0 * MARKER_PITCH)
        {
            let tangent = (gap[0] + gap[1]) / 2.0;
            let [p, q] = [
                face.point(tangent, face.normal(p)),
                face.point(tangent, face.normal(q)),
            ];
            let half = MARKER_PITCH / 2.0;
            let [a, b] = [face.normal(p), face.normal(q)];
            let strip = strip(face, [tangent - half, tangent + half], [a.min(b), a.max(b)]);
            if self.paint.hierarchy_strip_is_clear(
                paths,
                strip,
                [from, to],
                &[index],
                self.input.obstacles,
                work,
            )? {
                paths[index] = vec![p, q];
                break;
            }
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
fn endpoint(edge: &OrdinaryEdge, node: usize) -> usize {
    usize::from(edge.owners[1] == node)
}

#[cfg(any(test, feature = "oracle-probes"))]
fn approach(path: &[Point], endpoint: usize) -> [Point; 2] {
    if endpoint == 0 {
        [path[0], path[1]]
    } else {
        [path[path.len() - 1], path[path.len() - 2]]
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
fn strip(face: Face, tangent: [f64; 2], normal: [f64; 2]) -> Rectangle {
    let lo = face.point(tangent[0], normal[0]);
    let hi = face.point(tangent[1], normal[1]);
    Rectangle {
        x: lo.x,
        y: lo.y,
        width: hi.x - lo.x,
        height: hi.y - lo.y,
    }
}

#[cfg(test)]
mod tests;
