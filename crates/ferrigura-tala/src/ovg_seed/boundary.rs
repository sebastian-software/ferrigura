// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ovg,ovg_fastpath,tuning}.go.

use std::collections::HashSet;

use crate::Point;

use super::{
    Bounds, IndexError, IndexWork, MIN_PORT_CLEARANCE, VisibilitySeed, add_guarded_point, point_key,
};

const LAYER_PADDING: [f64; 3] = [20.0, 40.0, 60.0];

#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn has_port(self, sides: u8) -> bool {
        let bit = match self {
            Self::Top => 1,
            Self::Right => 8,
            Self::Bottom => 4,
            Self::Left => 2,
        };
        sides & bit != 0
    }

    fn allows_ray(self, port: Point, end: Point) -> bool {
        match self {
            Self::Top => port.x == end.x && port.y > end.y,
            Self::Right => port.y == end.y && port.x < end.x,
            Self::Bottom => port.x == end.x && port.y < end.y,
            Self::Left => port.y == end.y && port.x > end.x,
        }
    }

    fn extend(self, port: Point, padding: f64) -> Point {
        let Point { x, y } = port;
        match self {
            Self::Top => Point { x, y: y - padding },
            Self::Right => Point { x: x + padding, y },
            Self::Bottom => Point { x, y: y + padding },
            Self::Left => Point { x: x - padding, y },
        }
    }
}

pub(super) fn add(
    seed: &mut VisibilitySeed,
    bounds: &[Bounds],
    nearby: usize,
    extra_ports: &[Vec<usize>],
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    add_in_scope(seed, bounds, nearby, None, extra_ports, work)
}

#[derive(Clone, Copy)]
pub(super) struct Frames<'a> {
    pub parents: &'a [Option<usize>],
    pub containers: &'a [bool],
}

impl<'a> Frames<'a> {
    pub(super) fn ancestors(self, owner: usize) -> impl Iterator<Item = usize> + 'a {
        std::iter::successors(Some(owner), move |&node| self.parents[node])
    }

    pub(super) fn contains_guarded(
        self,
        ancestor: usize,
        owner: usize,
        work: &mut IndexWork<'_>,
    ) -> Result<bool, IndexError> {
        for current in self.ancestors(owner) {
            work.step()?;
            if current == ancestor {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[derive(Clone, Copy)]
struct PortsInScope<'a> {
    frames: Option<Frames<'a>>,
    extra: &'a [Vec<usize>],
}

pub(super) fn add_in_scope(
    seed: &mut VisibilitySeed,
    bounds: &[Bounds],
    nearby: usize,
    frames: Option<Frames<'_>>,
    extra_ports: &[Vec<usize>],
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    let Some(graph) = graph_bounds(bounds) else {
        return Ok(());
    };
    let obstacles: Vec<_> = bounds
        .iter()
        .copied()
        .enumerate()
        .skip(nearby)
        .filter_map(|(index, body)| frames.is_none_or(|f| !f.containers[index]).then_some(body))
        .collect();
    let mut occupied: HashSet<_> = seed.vertices.iter().map(|v| point_key(v.point)).collect();
    extend_layers(seed, &obstacles, &graph, &mut occupied, work)?;
    connect_ports(
        seed,
        bounds,
        &obstacles,
        &graph,
        &mut occupied,
        PortsInScope {
            frames,
            extra: extra_ports,
        },
        work,
    )?;
    add_corners(seed, &obstacles, &graph, &mut occupied, work)
}

pub(super) fn add_ranked(
    seed: &mut VisibilitySeed,
    obstacles: &[Bounds],
    extent: Bounds,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    let mut occupied: HashSet<_> = seed.vertices.iter().map(|v| point_key(v.point)).collect();
    extend_layers(seed, obstacles, &extent, &mut occupied, work)?;
    add_corners(seed, obstacles, &extent, &mut occupied, work)
}

fn graph_bounds(bounds: &[Bounds]) -> Option<Bounds> {
    let (first, rest) = bounds.split_first()?;
    Some(rest.iter().fold(
        Bounds {
            left: first.left,
            right: first.right,
            top: first.top,
            bottom: first.bottom,
        },
        |graph, node| Bounds {
            left: graph.left.min(node.left),
            right: graph.right.max(node.right),
            top: graph.top.min(node.top),
            bottom: graph.bottom.max(node.bottom),
        },
    ))
}

fn unobstructed(
    point: Point,
    bounds: &[Bounds],
    work: &mut IndexWork<'_>,
) -> Result<bool, IndexError> {
    for bound in bounds {
        work.step()?;
        if bound.near(point) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn extend_layers(
    seed: &mut VisibilitySeed,
    bounds: &[Bounds],
    graph: &Bounds,
    occupied: &mut HashSet<(u64, u64)>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    for padding in LAYER_PADDING {
        work.step()?;
        // Go's slice range reads just the vertices present at this layer's start.
        for index in 0..seed.vertices.len() {
            work.step()?;
            let port = seed.vertices[index].point;
            let side = if port.x == graph.right {
                Side::Right
            } else if port.x == graph.left {
                Side::Left
            } else if port.y == graph.bottom {
                Side::Bottom
            } else if port.y == graph.top {
                Side::Top
            } else {
                continue;
            };
            let point = side.extend(port, padding);
            if unobstructed(point, bounds, work)? {
                add_guarded_point(&mut seed.vertices, occupied, point, work)?;
            }
        }
    }
    Ok(())
}

fn connect_ports(
    seed: &mut VisibilitySeed,
    bounds: &[Bounds],
    obstacles: &[Bounds],
    graph: &Bounds,
    occupied: &mut HashSet<(u64, u64)>,
    scope: PortsInScope<'_>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    // Source owner map traversal has no ordering contract here.
    for padding in LAYER_PADDING {
        work.step()?;
        for owner in 0..seed.ports_by_node.len() {
            if ports_for(seed, scope.extra, owner).next().is_none() {
                continue;
            }
            work.step()?;
            let mut added = false;
            for (port, side) in port_directions(seed, scope.extra, owner, work)? {
                work.step()?;
                for point in exterior_points(port, graph, padding) {
                    work.step()?;
                    if ray_is_clear(seed, bounds, owner, side, [port, point], scope, work)?
                        && unobstructed(point, obstacles, work)?
                    {
                        add_guarded_point(&mut seed.vertices, occupied, point, work)?;
                        added = true;
                    }
                }
            }
            if !added {
                extend_isolated_ports(seed, scope.extra, owner, graph, occupied, work)?;
            }
        }
    }
    Ok(())
}

fn ports_for<'a>(
    seed: &'a VisibilitySeed,
    extra: &'a [Vec<usize>],
    owner: usize,
) -> impl Iterator<Item = usize> + 'a {
    seed.ports_by_node[owner]
        .iter()
        .chain(extra.get(owner).into_iter().flatten())
        .copied()
}

fn port_directions(
    seed: &VisibilitySeed,
    extra_ports: &[Vec<usize>],
    owner: usize,
    work: &mut IndexWork<'_>,
) -> Result<Vec<(Point, Side)>, IndexError> {
    let mut seen = HashSet::new();
    let mut ports = Vec::new();
    for index in ports_for(seed, extra_ports, owner) {
        work.step()?;
        if !seen.insert(index) {
            continue;
        }
        let vertex = &seed.vertices[index];
        let sides = vertex
            .owners
            .iter()
            .find(|entry| entry.node == owner)
            .expect("canonical port has owner")
            .sides;
        // Geo orientations visit the cardinal directions in this order.
        for side in [Side::Top, Side::Right, Side::Bottom, Side::Left] {
            if side.has_port(sides) {
                ports.push((vertex.point, side));
            }
        }
    }
    Ok(ports)
}

fn exterior_points(point: Point, graph: &Bounds, padding: f64) -> [Point; 4] {
    let Point { x, y } = point;
    [
        Point {
            x,
            y: graph.top - padding,
        },
        Point {
            x,
            y: graph.bottom + padding,
        },
        Point {
            x: graph.left - padding,
            y,
        },
        Point {
            x: graph.right + padding,
            y,
        },
    ]
}

fn ray_is_clear(
    seed: &VisibilitySeed,
    bounds: &[Bounds],
    owner: usize,
    side: Side,
    [port, end]: [Point; 2],
    scope: PortsInScope<'_>,
    work: &mut IndexWork<'_>,
) -> Result<bool, IndexError> {
    let allow_ports = side.allows_ray(port, end);
    for (node, bounds) in bounds.iter().enumerate() {
        work.step()?;
        let mut exempt = false;
        if allow_ports {
            for index in ports_for(seed, scope.extra, node) {
                work.step()?;
                let point = seed.vertices[index].point;
                if point == port || point == end {
                    exempt = true;
                    break;
                }
            }
        }
        if exempt || !bounds.blocks_axis_segment(port, end) {
            continue;
        }
        if let Some(frames) = scope.frames
            && frames.containers[node]
            && frames.contains_guarded(node, owner, work)?
        {
            continue;
        }
        return Ok(false);
    }
    Ok(true)
}

fn extend_isolated_ports(
    seed: &mut VisibilitySeed,
    extra_ports: &[Vec<usize>],
    owner: usize,
    graph: &Bounds,
    occupied: &mut HashSet<(u64, u64)>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    for (port, side) in port_directions(seed, extra_ports, owner, work)? {
        work.step()?;
        let point = side.extend(port, MIN_PORT_CLEARANCE);
        add_guarded_point(&mut seed.vertices, occupied, point, work)?;
        for padding in LAYER_PADDING {
            work.step()?;
            let [top, bottom, left, right] = exterior_points(point, graph, padding);
            let points = match side {
                Side::Top | Side::Bottom => [left, right],
                Side::Left | Side::Right => [top, bottom],
            };
            for exterior in points {
                add_guarded_point(&mut seed.vertices, occupied, exterior, work)?;
            }
        }
    }
    work.check()
}

fn add_corners(
    seed: &mut VisibilitySeed,
    bounds: &[Bounds],
    graph: &Bounds,
    occupied: &mut HashSet<(u64, u64)>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    for padding in LAYER_PADDING {
        work.step()?;
        let top = graph.top - padding;
        let bottom = graph.bottom + padding;
        let left = graph.left - padding;
        let right = graph.right + padding;
        for point in [
            Point { x: left, y: top },
            Point { x: right, y: top },
            Point {
                x: right,
                y: bottom,
            },
            Point { x: left, y: bottom },
        ] {
            if unobstructed(point, bounds, work)? {
                add_guarded_point(&mut seed.vertices, occupied, point, work)?;
            }
        }
    }
    work.check()
}
