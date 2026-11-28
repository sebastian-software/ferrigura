// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/ordinary_fan_lanes.go.

use std::collections::HashMap;

use crate::{Error, NodeGeometry, Point};

use super::super::grid::charge_sort;
use super::detours::paint::{CORNER_RADIUS, MARKER_PITCH, PaintObstacles};
use super::shortcut::geometry::segments_meet;
use super::shortcut::{length, orthogonal};
use super::{OrdinaryEdge, PortShape, Rectangle, RouteObstacles, step};

const INPUT_LIMIT: usize = 256;
const EPSILON: f64 = 1e-6;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Face {
    Top,
    Bottom,
    Left,
    Right,
}

impl Face {
    pub(super) fn identify(node: &NodeGeometry, tip: Point, next: Point) -> Option<Self> {
        if tip.x == next.x && tip.y == node.y && next.y < tip.y {
            Some(Self::Top)
        } else if tip.x == next.x && tip.y == node.y + node.height && next.y > tip.y {
            Some(Self::Bottom)
        } else if tip.y == next.y && tip.x == node.x && next.x < tip.x {
            Some(Self::Left)
        } else if tip.y == next.y && tip.x == node.x + node.width && next.x > tip.x {
            Some(Self::Right)
        } else {
            None
        }
    }

    pub(super) fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub(super) fn tangent(self, point: Point) -> f64 {
        match self {
            Self::Top | Self::Bottom => point.x,
            Self::Left | Self::Right => point.y,
        }
    }

    pub(super) fn normal(self, point: Point) -> f64 {
        match self {
            Self::Top | Self::Bottom => point.y,
            Self::Left | Self::Right => point.x,
        }
    }

    pub(super) fn point(self, tangent: f64, normal: f64) -> Point {
        match self {
            Self::Top | Self::Bottom => Point {
                x: tangent,
                y: normal,
            },
            Self::Left | Self::Right => Point {
                x: normal,
                y: tangent,
            },
        }
    }

    pub(super) fn span(self, node: &NodeGeometry) -> [f64; 2] {
        let [x, y] = Rectangle::from(node).limits();
        match self {
            Self::Top | Self::Bottom => x,
            Self::Left | Self::Right => y,
        }
    }
}

#[derive(Clone, Copy)]
struct Arrival {
    target: usize,
    face: Face,
    track: f64,
    increasing: bool,
}

fn arrival(
    obstacles: RouteObstacles<'_>,
    edge: usize,
    path: &[Point],
    labeled: bool,
) -> Option<Arrival> {
    let edge = &obstacles.edges[edge];
    let nodes = obstacles.nodes;
    let [source, target] = edge.owners;
    if path.len() != 4
        || edge.invisible
        || source == target
        || labeled
        || edge.arrowheads[1] != "triangle"
        || !matches!(edge.arrowheads[0].as_str(), "" | "none")
        || [source, target]
            .into_iter()
            .any(|owner| obstacles.port_shape(owner) != PortShape::Square)
        || !orthogonal(path)
    {
        return None;
    }
    let face = Face::identify(&nodes[target], path[3], path[2])?;
    if Face::identify(&nodes[source], path[0], path[1])? != face.opposite() {
        return None;
    }
    Some(Arrival {
        target,
        face,
        track: face.normal(path[1]),
        increasing: face.tangent(path[2]) > face.tangent(path[1]),
    })
}

struct Track {
    arrival: Arrival,
    edges: Vec<usize>,
}

/// Separates coincident dogleg arrivals on an ordinary flat rectangle.
/// Only indices in `selected` can move. All other routes remain obstacles.
/// `texts` contains already-positioned label paint, including edge masks.
/// # Errors
/// Returns invalid graph for mismatched route inventory or unknown edges.
/// Oversized inputs and exhausted optional passes keep all original paths.
pub fn refine_ordinary_fan_lanes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    texts: &[Rectangle],
    selected: &[usize],
    work: &mut usize,
) -> Result<(), Error> {
    refine_fan_lanes_with_obstacles(
        RouteObstacles::flat(nodes, edges),
        paths,
        labeled,
        texts,
        selected,
        work,
    )
}

pub(crate) fn refine_fan_lanes_with_obstacles(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    texts: &[Rectangle],
    selected: &[usize],
    work: &mut usize,
) -> Result<(), Error> {
    match fan_stage(obstacles, paths, labeled, texts, selected, work) {
        Err(Error::WorkLimit) => Ok(()),
        result => result,
    }
}

fn fan_stage(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    texts: &[Rectangle],
    selected: &[usize],
    work: &mut usize,
) -> Result<(), Error> {
    let RouteObstacles { nodes, edges, .. } = obstacles;
    if selected.len() < 2
        || selected.len() > edges.len()
        || nodes.len() > INPUT_LIMIT
        || edges.len() > INPUT_LIMIT
        || paths.len() > INPUT_LIMIT
        || paths.iter().map(Vec::len).sum::<usize>() > INPUT_LIMIT
    {
        return Ok(());
    }
    if !obstacles.has_valid_inventory()
        || edges.len() != paths.len()
        || edges.len() != labeled.len()
        || edges
            .iter()
            .flat_map(|e| e.owners)
            .any(|owner| owner >= nodes.len())
        || selected.iter().any(|&edge| edge >= edges.len())
    {
        return Err(Error::InvalidGraph);
    }
    let tracks = overlapping_tracks(obstacles, paths, labeled, selected, work)?;
    if tracks.is_empty() {
        return Ok(());
    }
    let Some(paint) = PaintObstacles::new(nodes, edges, paths, texts, work)? else {
        return Ok(());
    };
    let mut staged = paths.to_vec();
    for track in tracks {
        split_track(&paint, obstacles, &mut staged, track, work)?;
    }
    paths.clone_from_slice(&staged);
    Ok(())
}

fn overlapping_tracks(
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    labeled: &[bool],
    selected: &[usize],
    work: &mut usize,
) -> Result<Vec<Track>, Error> {
    let mut tracks = Vec::<Track>::new();
    let mut indices = HashMap::new();
    for &index in selected {
        step(work)?;
        let Some(arrival) = arrival(obstacles, index, &paths[index], labeled[index]) else {
            continue;
        };
        let lane = if arrival.track == 0.0 {
            0
        } else {
            arrival.track.to_bits()
        };
        let key = (arrival.target, arrival.face, lane, arrival.increasing);
        let group = *indices.entry(key).or_insert_with(|| {
            let group = tracks.len();
            tracks.push(Track {
                arrival,
                edges: Vec::new(),
            });
            group
        });
        tracks[group].edges.push(index);
    }
    tracks.retain(|track| {
        if !(2..=8).contains(&track.edges.len()) {
            return false;
        }
        let face = track.arrival.face;
        let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
        for &edge in &track.edges {
            let p = &paths[edge];
            let [a, b] = [face.tangent(p[1]), face.tangent(p[2])];
            low = low.max(a.min(b));
            high = high.min(a.max(b));
        }
        high - low >= 2.0 * CORNER_RADIUS
    });
    Ok(tracks)
}

fn split_track(
    paint: &PaintObstacles<'_>,
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    Track {
        arrival,
        edges: mut group,
    }: Track,
    work: &mut usize,
) -> Result<(), Error> {
    let face = arrival.face;
    charge_sort(work, group.len())?;
    group.sort_by(|&left, &right| {
        let first = |index: usize| face.tangent(paths[index][0]);
        let target = |index: usize| face.tangent(paths[index][3]);
        first(left)
            .total_cmp(&first(right))
            .then_with(|| target(left).total_cmp(&target(right)))
    });
    let mut source_count = vec![0; paint.nodes.len()];
    let mut source_rank = vec![0; paint.nodes.len()];
    for &edge in &group {
        source_count[paint.edges[edge].owners[0]] += 1;
    }
    let first = &paths[group[0]];
    let sign = 1.0_f64.copysign(face.normal(first[3]) - face.normal(first[0]));
    let order = if arrival.increasing { -sign } else { sign };
    let [low, high] = face.span(&paint.nodes[arrival.target]);
    let anchor = face.tangent(first[3]);
    let share_tip = group
        .iter()
        .all(|&edge| face.tangent(paths[edge][3]) == anchor);
    let intervals = (group.len() - 1) as f64;
    let pitch = (3.0 * MARKER_PITCH).min((high - low - MARKER_PITCH) / intervals);
    if pitch < MARKER_PITCH {
        return Ok(());
    }

    let mut proposed = Vec::<[Point; 4]>::new();
    let (mut before, mut after) = (0.0, 0.0);
    let mut last_target = f64::NEG_INFINITY;
    for (rank, &edge) in group.iter().enumerate() {
        step(work)?;
        let p = &paths[edge];
        let source = paint.edges[edge].owners[0];
        let lanes = source_count[source];
        let mut src = face.tangent(p[0]);
        if lanes > 1 {
            let [low, high] = face.span(&paint.nodes[source]);
            let spread = (lanes - 1) as f64 * MARKER_PITCH;
            let first = (low + MARKER_PITCH / 2.0)
                .max((src - spread / 2.0).min(high - MARKER_PITCH / 2.0 - spread));
            src = first + source_rank[source] as f64 * MARKER_PITCH;
            if src > high - MARKER_PITCH / 2.0 {
                return Ok(());
            }
        }
        source_rank[source] += 1;
        let track = arrival.track + order * CORNER_RADIUS * (rank as f64 - intervals / 2.0);
        let min_slot = (low + MARKER_PITCH / 2.0).max(last_target + MARKER_PITCH);
        let max_slot = high - MARKER_PITCH / 2.0 - (intervals - rank as f64) * MARKER_PITCH;
        if max_slot < min_slot {
            return Ok(());
        }
        let desired = if share_tip {
            let steps = if arrival.increasing {
                rank as f64 - intervals
            } else {
                rank as f64
            };
            min_slot.max(max_slot.min(anchor + steps * pitch))
        } else if arrival.increasing {
            min_slot
        } else {
            max_slot
        };
        let start = face.point(src, face.normal(p[0]));
        let first = face.point(src, track);
        let mut candidate = None;
        for offset in [0.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0] {
            let dst = if arrival.increasing {
                desired + offset
            } else {
                desired - offset
            };
            if dst < min_slot || dst > max_slot {
                continue;
            }
            let end = face.point(dst, face.normal(p[3]));
            if (dst > src) != arrival.increasing
                || (dst - src).abs() < 2.0 * CORNER_RADIUS
                || sign * (track - face.normal(start)) < 2.0 * CORNER_RADIUS
                || sign * (face.normal(end) - track) < 2.0 * CORNER_RADIUS
            {
                continue;
            }
            let path = [start, first, face.point(dst, track), end];
            if arrival_lane_clear(paint, obstacles, paths, edge, &path, &group, work)? {
                candidate = Some(path);
                last_target = dst;
                break;
            }
        }
        let Some(candidate) = candidate else {
            return Ok(());
        };
        if proposed.iter().any(|other| {
            other
                .windows(2)
                .any(|a| candidate.windows(2).any(|b| segments_meet(a, b)))
        }) {
            return Ok(());
        }
        before += length(p);
        after += length(&candidate);
        proposed.push(candidate);
    }
    if after <= before + EPSILON {
        for (edge, path) in group.into_iter().zip(proposed) {
            paths[edge] = path.to_vec();
        }
    }
    Ok(())
}

fn arrival_lane_clear(
    paint: &PaintObstacles<'_>,
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    edge: usize,
    points: &[Point],
    group: &[usize],
    work: &mut usize,
) -> Result<bool, Error> {
    if obstacles.parents.is_empty() {
        return paint.corridor_ignoring_moving(paths, edge, points, group, work);
    }
    let [from, to] = obstacles.edges[edge].owners;
    let mut allowed = vec![from, to];
    for (index, node) in obstacles.nodes.iter().enumerate() {
        step(work)?;
        if index == from || index == to {
            continue;
        }
        if !obstacles.ancestor(from, index, work)? && !obstacles.ancestor(to, index, work)? {
            continue;
        }
        let [horizontal, vertical] = Rectangle::from(node).limits();
        let region = |p: &Point| {
            [
                p.x < horizontal[0],
                p.x > horizontal[1],
                p.y < vertical[0],
                p.y > vertical[1],
            ]
        };
        if obstacles.port_shape(index) != PortShape::Square
            || points.iter().map(region).ne(paths[edge].iter().map(region))
        {
            return Ok(false);
        }
        allowed.push(index);
    }
    paint
        .without_nodes(&allowed)
        .hierarchy_corridor_ignoring_moving(paths, edge, points, group, obstacles, work)
}

#[cfg(test)]
mod tests;
