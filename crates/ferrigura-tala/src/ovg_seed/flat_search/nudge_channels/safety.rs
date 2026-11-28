// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{nudge_channels,port_interior_balance,edge_simplify}.go
// and internal/quality/{inspection,inspection_geometry,inspection_labels,crossings}.go.

use crate::balance::{collinear_overlap, non_shared_crossing};
use crate::{Error, NodeGeometry, Point};

use super::super::flavors::segment_intersection;
use super::super::work::RouteScan;
use super::{
    EPSILON, OrdinaryEdge, PortShape, Proposal, Rectangle, RoutePoint, SPACING, shape_for,
};

#[derive(Clone, Copy)]
pub(crate) struct RouteObstacles<'a> {
    pub nodes: &'a [NodeGeometry],
    pub edges: &'a [OrdinaryEdge],
    pub shapes: Option<&'a [PortShape]>,
    pub parents: &'a [Option<usize>],
}

impl<'a> RouteObstacles<'a> {
    pub(in crate::ovg_seed::flat_search) fn flat(
        nodes: &'a [NodeGeometry],
        edges: &'a [OrdinaryEdge],
    ) -> Self {
        Self {
            nodes,
            edges,
            shapes: None,
            parents: &[],
        }
    }

    pub(in crate::ovg_seed::flat_search) fn has_valid_inventory(self) -> bool {
        (self.parents.is_empty() || self.parents.len() == self.nodes.len())
            && self
                .shapes
                .is_none_or(|shapes| shapes.len() == self.nodes.len())
    }

    pub(crate) fn port_shape(self, node: usize) -> PortShape {
        shape_for(self.shapes, node)
    }

    fn rectangular(self, node: usize) -> bool {
        self.port_shape(node) == PortShape::Square
    }

    pub(in crate::ovg_seed::flat_search) fn ancestor(
        self,
        mut child: usize,
        node: usize,
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        let mut depth = 0;
        while let Some(&Some(parent)) = self.parents.get(child) {
            work.step()?;
            if parent == node {
                return Ok(true);
            }
            depth += 1;
            if depth >= self.parents.len() || parent >= self.parents.len() {
                return Err(Error::InvalidGraph);
            }
            child = parent;
        }
        Ok(false)
    }

    pub(in crate::ovg_seed::flat_search) fn endpoint_ancestor(
        self,
        edge: usize,
        node: usize,
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        let owners = self.edges[edge].owners;
        Ok(!owners.contains(&node)
            && (self.ancestor(owners[0], node, work)? || self.ancestor(owners[1], node, work)?))
    }

    pub(in crate::ovg_seed::flat_search) fn inspect(
        self,
        paths: &[Vec<Point>],
        work: &mut impl RouteScan,
    ) -> Result<Metrics, Error> {
        inspect_with_ancestors(
            self.nodes,
            self.edges,
            paths,
            |node| self.rectangular(node),
            |route, node, work| self.endpoint_ancestor(route, node, work),
            work,
        )
    }

    pub(crate) fn count_text_occlusions(
        self,
        paths: &[Vec<Point>],
        texts: &[PositionedText],
        work: &mut impl RouteScan,
    ) -> Result<usize, Error> {
        inspect_text(
            self.nodes,
            self.edges,
            paths,
            texts,
            |node| self.rectangular(node),
            |owner, node, work| match owner {
                TextOwner::Node(owner) => Ok(owner == node || self.ancestor(owner, node, work)?),
                TextOwner::Edge(owner) => self.endpoint_ancestor(owner, node, work),
            },
            work,
        )
    }
}

#[derive(Default)]
pub(in crate::ovg_seed::flat_search) struct Metrics {
    pub obstructions: usize,
    pub crossings: usize,
    pub interior_crossings: usize,
    pub length: f64,
}

pub(crate) fn inspect(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &[Vec<Point>],
    rectangular: impl Fn(usize) -> bool,
    work: &mut usize,
) -> Result<Metrics, Error> {
    inspect_with_ancestors(nodes, edges, paths, rectangular, |_, _, _| Ok(false), work)
}

fn inspect_with_ancestors<W: RouteScan>(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &[Vec<Point>],
    rectangular: impl Fn(usize) -> bool,
    ancestor: impl Fn(usize, usize, &mut W) -> Result<bool, Error>,
    work: &mut W,
) -> Result<Metrics, Error> {
    let mut result = Metrics::default();
    let mut sum_size = 0.0;
    for node in nodes {
        work.step()?;
        sum_size += (node.width + node.height) / 2.0;
    }
    let scale = (sum_size / nodes.len().max(1) as f64).max(1.0);
    for (index, (edge, path)) in edges.iter().zip(paths).enumerate() {
        work.step()?;
        if edge.invisible {
            continue;
        }
        let mut length = 0.0;
        for pair in path.windows(2) {
            work.step()?;
            length += distance(pair[0], pair[1]);
        }
        result.length += length / scale;
        for (other_edge, other) in edges[index + 1..].iter().zip(&paths[index + 1..]) {
            work.step()?;
            if other_edge.invisible {
                continue;
            }
            for first in path.windows(2) {
                work.step()?;
                for second in other.windows(2) {
                    work.step()?;
                    if non_shared_crossing(first, second) {
                        result.crossings += 1;
                        result.interior_crossings += usize::from(interior_crossing(first, second));
                    }
                }
            }
        }
        for (owner, node) in nodes.iter().enumerate() {
            work.step()?;
            if !rectangular(owner) || ancestor(index, owner, work)? {
                continue;
            }
            for (leg, pair) in path.windows(2).enumerate() {
                work.step()?;
                if (leg == 0 && edge.owners[0] == owner)
                    || (leg + 2 == path.len() && edge.owners[1] == owner)
                {
                    continue;
                }
                if enters_box(Rectangle::from(node), pair[0], pair[1]) {
                    result.obstructions += 1;
                    break;
                }
            }
        }
    }
    if !result.length.is_finite() {
        return Err(Error::InvalidGraph);
    }
    Ok(result)
}

fn interior_crossing(first: &[Point], second: &[Point]) -> bool {
    let [a, b, c, d] = [first[0], first[1], second[0], second[1]];
    let orientation =
        |p: Point, q: Point, r: Point| (q.y - p.y) * (r.x - p.x) - (q.x - p.x) * (r.y - p.y);
    orientation(a, b, c) != 0.0
        && orientation(a, b, d) != 0.0
        && orientation(c, d, a) != 0.0
        && orientation(c, d, b) != 0.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOwner {
    Node(usize),
    Edge(usize),
}

/// Text geometry at the current retained node or route label position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedText {
    pub owner: TextOwner,
    pub area: Rectangle,
}

/// Computes Go's rectangular text occlusion metric for a flat drawing from
/// the current label boxes and matching connector points.
///
/// # Errors
/// Returns invalid graph for mismatched paths or unknown label owners, and a
/// work limit when complete inspection exceeds the remaining work.
pub fn count_text_occlusions(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &[Vec<Point>],
    texts: &[PositionedText],
    work: &mut usize,
) -> Result<usize, Error> {
    count_text_occlusions_with_bodies(nodes, edges, paths, texts, |_| true, work)
}

pub(crate) fn count_text_occlusions_with_bodies(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &[Vec<Point>],
    texts: &[PositionedText],
    rectangular: impl Fn(usize) -> bool,
    work: &mut usize,
) -> Result<usize, Error> {
    inspect_text(
        nodes,
        edges,
        paths,
        texts,
        rectangular,
        |owner, node, _| Ok(owner == TextOwner::Node(node)),
        work,
    )
}

fn inspect_text<W: RouteScan>(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &[Vec<Point>],
    texts: &[PositionedText],
    rectangular: impl Fn(usize) -> bool,
    ancestor: impl Fn(TextOwner, usize, &mut W) -> Result<bool, Error>,
    work: &mut W,
) -> Result<usize, Error> {
    if edges.len() != paths.len() {
        return Err(Error::InvalidGraph);
    }
    work.step()?;
    let mut visible = Vec::new();
    for &text in texts {
        work.step()?;
        if text.area.width <= 0.0 || text.area.height <= 0.0 {
            continue;
        }
        match text.owner {
            TextOwner::Node(node) if node >= nodes.len() => return Err(Error::InvalidGraph),
            TextOwner::Edge(edge)
                if edges.get(edge).ok_or(Error::InvalidGraph)?.invisible
                    || paths[edge].len() < 2 =>
            {
                continue;
            }
            _ => {}
        }
        visible.push(text);
    }
    let mut inside = 0;
    for (index, text) in visible.iter().enumerate() {
        work.step()?;
        for other in &visible[..index] {
            work.step()?;
            inside += usize::from(boxes_overlap(text.area, other.area));
        }
        for (node, bounds) in nodes.iter().enumerate() {
            work.step()?;
            if !rectangular(node) {
                continue;
            }
            let box_area = Rectangle::from(bounds);
            if boxes_overlap(text.area, box_area)
                && !(ancestor(text.owner, node, work)? && box_covers(box_area, text.area))
            {
                inside += 1;
            }
        }
        for (index, (edge, path)) in edges.iter().zip(paths).enumerate() {
            work.step()?;
            if edge.invisible || text.owner == TextOwner::Edge(index) {
                continue;
            }
            for leg in path.windows(2) {
                work.step()?;
                if enters_box(text.area, leg[0], leg[1]) {
                    inside += 1;
                    break;
                }
            }
        }
    }
    Ok(inside)
}

fn boxes_overlap(first: Rectangle, second: Rectangle) -> bool {
    first.x < second.x + second.width
        && second.x < first.x + first.width
        && first.y < second.y + second.height
        && second.y < first.y + first.height
}

fn box_covers(outer: Rectangle, inner: Rectangle) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

pub(super) fn proposal_safe(
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    proposal: &Proposal,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    let mut candidates = paths.to_vec();
    let mut changed = vec![false; paths.len()];
    for (route, candidate) in candidates.iter_mut().enumerate() {
        for (point, current) in candidate.iter_mut().enumerate() {
            work.step()?;
            if let Some(replacement) = proposal.get(&RoutePoint { route, point }) {
                changed[route] |= current != replacement;
                *current = *replacement;
            }
        }
        if changed[route] && !route_safe(obstacles, route, &paths[route], candidate, work)? {
            return Ok(false);
        }
    }
    for (i, first) in paths.iter().enumerate() {
        for (j, second) in paths.iter().enumerate().skip(i + 1) {
            if !changed[i] && !changed[j] {
                continue;
            }
            // The ordinary input describes linear, possibly diagonal paths.
            let [old_first, new_first] = [first, &candidates[i]];
            let [old_second, new_second] = [second, &candidates[j]];
            if !contacts_safe(old_first, new_first, old_second, new_second, work)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn route_safe(
    obstacles: RouteObstacles<'_>,
    route: usize,
    before: &[Point],
    after: &[Point],
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    if before.len() < 2 || after.len() < 2 {
        return Ok(false);
    }
    let [first, last] = [0, before.len() - 1];
    if before[first] != after[first]
        || before[last] != after[last]
        || !same_direction(before[0], before[1], after[0], after[1])
        || !same_direction(before[last - 1], before[last], after[last - 1], after[last])
    {
        return Ok(false);
    }
    for pair in after.windows(2) {
        let mut unchanged = false;
        for original in before.windows(2) {
            work.step()?;
            if pair == original {
                unchanged = true;
                break;
            }
        }
        if unchanged {
            continue;
        }
        let [a, b] = [pair[0], pair[1]];
        if a.x != b.x && a.y != b.y {
            return Ok(false);
        }
        for (owner, node) in obstacles.nodes.iter().enumerate() {
            work.step()?;
            if node.width <= 0.0
                || node.height <= 0.0
                || obstacles.endpoint_ancestor(route, owner, work)?
            {
                continue;
            }
            if enters_inset(Rectangle::from(node), a, b) {
                return Ok(false);
            }
        }
    }
    let mut before_length = 0.0;
    let mut after_length = 0.0;
    let mut nonzero = Vec::new();
    for (i, &point) in after.iter().enumerate() {
        work.step()?;
        if !point.x.is_finite() || !point.y.is_finite() {
            return Ok(false);
        }
        if i > 0 {
            let old = distance(before[i - 1], before[i]);
            let new = distance(after[i - 1], after[i]);
            before_length += old;
            after_length += new;
            if new > EPSILON && new + EPSILON < old.min(SPACING) {
                return Ok(false);
            }
        }
        if nonzero.last() != Some(&point) {
            nonzero.push(point);
        }
    }
    if after_length > before_length + EPSILON {
        return Ok(false);
    }
    for triple in nonzero.windows(3) {
        let [a, b, c] = [triple[0], triple[1], triple[2]];
        if (b.x - a.x) * (c.x - b.x) + (b.y - a.y) * (c.y - b.y) < 0.0 {
            return Ok(false);
        }
    }
    for (i, a) in nonzero.windows(2).enumerate() {
        for b in nonzero.windows(2).skip(i + 2) {
            work.step()?;
            if intersects(a, b) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn contacts_safe(
    before: &[Point],
    after: &[Point],
    other_before: &[Point],
    other_after: &[Point],
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    let (mut before_crossings, mut after_crossings) = (0, 0);
    for (old_first, new_first) in before.windows(2).zip(after.windows(2)) {
        for (old_second, new_second) in other_before.windows(2).zip(other_after.windows(2)) {
            work.step()?;
            before_crossings += usize::from(non_shared_crossing(old_first, old_second));
            after_crossings += usize::from(non_shared_crossing(new_first, new_second));
            if (collinear_overlap(old_first, old_second) == 0.0
                && collinear_overlap(new_first, new_second) > 0.0)
                || (!intersects(old_first, old_second) && intersects(new_first, new_second))
            {
                return Ok(false);
            }
        }
    }
    Ok(after_crossings <= before_crossings)
}

fn intersects(first: &[Point], second: &[Point]) -> bool {
    segment_intersection(first[0], first[1], second[0], second[1]).is_some()
}

fn distance(a: Point, b: Point) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

pub(crate) fn same_direction(a: Point, b: Point, c: Point, d: Point) -> bool {
    let [dx, dy] = [b.x - a.x, b.y - a.y];
    let [u, v] = [d.x - c.x, d.y - c.y];
    dx * u + dy * v > 0.0 && dx * v == dy * u
}

pub(crate) fn enters_inset(rectangle: Rectangle, a: Point, b: Point) -> bool {
    let [[left, right], [top, bottom]] = rectangle.limits();
    let [left, right, top, bottom] = [
        left + EPSILON,
        right - EPSILON,
        top + EPSILON,
        bottom - EPSILON,
    ];
    if a.y == b.y {
        top < a.y && a.y < bottom && a.x.min(b.x) < right && a.x.max(b.x) > left
    } else if a.x == b.x {
        left < a.x && a.x < right && a.y.min(b.y) < bottom && a.y.max(b.y) > top
    } else {
        true
    }
}

pub(crate) fn enters_box(rectangle: Rectangle, a: Point, b: Point) -> bool {
    if rectangle.width <= 0.0 || rectangle.height <= 0.0 || a == b {
        return false;
    }
    let [[left, right], [top, bottom]] = rectangle.limits();
    let (mut low, mut high) = (0.0_f64, 1.0_f64);
    for [start, delta, lower, upper] in
        [[a.x, b.x - a.x, left, right], [a.y, b.y - a.y, top, bottom]]
    {
        if delta == 0.0 {
            if start <= lower || start >= upper {
                return false;
            }
            continue;
        }
        let one = (lower - start) / delta;
        let two = (upper - start) / delta;
        low = low.max(one.min(two));
        high = high.min(one.max(two));
        if low >= high {
            return false;
        }
    }
    low < high
}
