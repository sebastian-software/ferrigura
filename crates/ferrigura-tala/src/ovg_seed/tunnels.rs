// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{tunnel,ovg,tuning}.go and internal/layoutgraph/node.go.

use std::collections::{HashMap, HashSet};

use crate::Point;

use super::{
    Bounds, IndexError, IndexWork, PortOwner, PortShape, TunnelVisibility, Vertex, VisibilitySeed,
    boundary::Frames, point_key,
};

const SPACING: f64 = 40.0;

#[derive(Clone, Copy)]
pub(super) struct Span {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Copy)]
pub(super) enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    fn axes(self, node: &Bounds) -> [Span; 2] {
        let x = Span {
            start: node.left,
            end: node.right,
        };
        let y = Span {
            start: node.top,
            end: node.bottom,
        };
        match self {
            Self::Horizontal => [x, y],
            Self::Vertical => [y, x],
        }
    }

    fn point(self, along: f64, across: f64) -> Point {
        match self {
            Self::Horizontal => Point {
                x: along,
                y: across,
            },
            Self::Vertical => Point {
                x: across,
                y: along,
            },
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct TunnelScope<'a> {
    pub nearby: usize,
    pub frames: Option<Frames<'a>>,
    pub incident: Option<&'a [Vec<usize>]>,
    pub extra_ports: &'a [Vec<usize>],
    pub shapes: Option<&'a [PortShape]>,
}

#[derive(Clone, Copy)]
pub(super) struct PreparedTunnel {
    owners: [usize; 2],
    points: [Point; 2],
}

pub(super) fn add(
    seed: VisibilitySeed,
    bounds: &[Bounds],
    edges: &[[usize; 2]],
    scope: TunnelScope<'_>,
    work: &mut IndexWork<'_>,
) -> Result<TunnelVisibility, IndexError> {
    work.check()?;
    let tunnels = prepare_tunnels(bounds, edges, scope, work)?;
    let mut graph = TunnelVisibility {
        vertices: seed.vertices,
        ports_by_node: seed.ports_by_node,
        tunnel_links: Vec::new(),
    };
    for (ports, additions) in graph.ports_by_node.iter_mut().zip(scope.extra_ports) {
        ports.extend(additions.iter().copied());
    }
    apply_tunnels(&mut graph, &tunnels, work)?;
    Ok(graph)
}

pub(super) fn prepare_tunnels(
    bounds: &[Bounds],
    edges: &[[usize; 2]],
    scope: TunnelScope<'_>,
    work: &mut IndexWork<'_>,
) -> Result<Vec<PreparedTunnel>, IndexError> {
    work.check()?;
    if scope.nearby > bounds.len()
        || scope
            .incident
            .is_some_and(|incident| incident.len() != bounds.len())
        || scope
            .shapes
            .is_some_and(|shapes| shapes.len() != bounds.len())
    {
        return Err(IndexError::InvalidGeometry);
    }
    let incidence;
    let incident = if let Some(incident) = scope.incident {
        incident
    } else {
        // Reuse the authored incident order instead of rescanning the complete
        // edge list for each endpoint.
        let mut slots = vec![Vec::new(); bounds.len()];
        for (index, &[a, b]) in edges.iter().enumerate() {
            slots
                .get_mut(a)
                .ok_or(IndexError::InvalidGeometry)?
                .push(index);
            if a != b {
                slots
                    .get_mut(b)
                    .ok_or(IndexError::InvalidGeometry)?
                    .push(index);
            }
        }
        incidence = slots;
        &incidence
    };
    let mut prepared = Vec::new();
    let mut seen = HashSet::new();
    for node in scope.nearby..bounds.len() {
        work.step()?;
        if scope
            .shapes
            .is_some_and(|shapes| matches!(shapes[node], PortShape::Table(_)))
        {
            continue;
        }
        for &index in &incident[node] {
            work.step()?;
            let &[a, b] = edges.get(index).ok_or(IndexError::InvalidGeometry)?;
            if a >= bounds.len() || b >= bounds.len() {
                return Err(IndexError::InvalidGeometry);
            }
            let other = if a == node {
                b
            } else if b == node {
                a
            } else {
                return Err(IndexError::InvalidGeometry);
            };
            if node == other || !seen.insert([node.min(other), node.max(other)]) {
                continue;
            }
            work.check()?;
            let a_b = is_descendant(node, other, scope.frames, work)?;
            let b_a = is_descendant(other, node, scope.frames, work)?;
            if a_b || b_a {
                continue;
            }
            let Some((axis, first, second, ranges)) =
                tunnel_ranges_guarded(bounds, [node, other], scope, SPACING, work)?
            else {
                continue;
            };
            let mut count = 0;
            for &edge in &incident[node] {
                work.step()?;
                if edges
                    .get(edge)
                    .ok_or(IndexError::InvalidGeometry)?
                    .contains(&other)
                {
                    count += 1;
                }
            }
            let (from, to) = if first.start > second.start {
                (first.start, second.end)
            } else {
                (first.end, second.start)
            };
            let mut remaining =
                f64::from(u32::try_from(count).map_err(|_| IndexError::InvalidGeometry)?);
            for range in ranges {
                work.step()?;
                let length = range.end - range.start;
                let fit = (length / SPACING).floor().min(remaining);
                let mut number = 1.0;
                while number <= fit {
                    work.step()?;
                    let place = (range.start + number * length / (fit + 1.0)).round();
                    // Go reserves the two derived endpoints here. Attaching
                    // them to the OVG reserves another node only for a new point.
                    for _ in 0..2 {
                        work.step()?;
                        work.reserve_node()?;
                    }
                    work.step()?;
                    prepared.push(PreparedTunnel {
                        owners: [node, other],
                        points: [axis.point(from, place), axis.point(to, place)],
                    });
                    number += 1.0;
                    remaining -= 1.0;
                }
            }
        }
    }
    Ok(prepared)
}

fn is_descendant(
    owner: usize,
    ancestor: usize,
    frames: Option<Frames<'_>>,
    work: &mut IndexWork<'_>,
) -> Result<bool, IndexError> {
    if let Some(frames) = frames {
        frames.contains_guarded(ancestor, owner, work)
    } else {
        work.step()?;
        Ok(owner == ancestor)
    }
}

pub(super) fn apply_tunnels(
    graph: &mut TunnelVisibility,
    tunnels: &[PreparedTunnel],
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    let mut occupied: HashMap<_, _> = graph
        .vertices
        .iter()
        .enumerate()
        .map(|(index, vertex)| (point_key(vertex.point), index))
        .collect();
    for tunnel in tunnels {
        work.step()?;
        let mut slots = [0; 2];
        for (end, slot) in slots.iter_mut().enumerate() {
            work.step()?;
            *slot = add_endpoint(
                graph,
                &mut occupied,
                tunnel.owners[end],
                tunnel.points[end],
                work,
            )?;
        }
        work.connect(&mut graph.tunnel_links, slots)?;
    }
    work.check()
}

fn add_endpoint(
    graph: &mut TunnelVisibility,
    occupied: &mut HashMap<(u64, u64), usize>,
    owner: usize,
    point: Point,
    work: &mut IndexWork<'_>,
) -> Result<usize, IndexError> {
    work.step()?;
    let index = match occupied.entry(point_key(point)) {
        std::collections::hash_map::Entry::Occupied(slot) => {
            work.step()?;
            *slot.get()
        }
        std::collections::hash_map::Entry::Vacant(slot) => {
            work.reserve_node()?;
            let index = graph.vertices.len();
            graph.vertices.push(Vertex {
                point,
                owners: Vec::new(),
            });
            slot.insert(index);
            index
        }
    };
    let metadata = &mut graph.vertices[index].owners;
    if let Err(position) = metadata.binary_search_by_key(&owner, |entry| entry.node) {
        metadata.insert(
            position,
            PortOwner {
                node: owner,
                sides: 0,
                center: false,
            },
        );
    }
    graph.ports_by_node[owner].push(index);
    Ok(index)
}

pub(super) type TunnelRanges = (Axis, Span, Span, Vec<Span>);

pub(super) fn tunnel_ranges(
    bounds: &[Bounds],
    a: usize,
    b: usize,
    excluded: &[bool],
    minimum_span: f64,
) -> Option<TunnelRanges> {
    scan_tunnel_ranges(
        bounds,
        [a, b],
        minimum_span,
        |index| excluded.get(index) == Some(&true),
        None,
    )
    .expect("unmetered range scan cannot fail")
}

pub(super) fn tunnel_ranges_guarded(
    bounds: &[Bounds],
    [a, b]: [usize; 2],
    scope: TunnelScope<'_>,
    minimum_span: f64,
    work: &mut IndexWork<'_>,
) -> Result<Option<TunnelRanges>, IndexError> {
    work.check()?;
    scan_tunnel_ranges(
        bounds,
        [a, b],
        minimum_span,
        |index| index < scope.nearby,
        Some((scope.frames, work)),
    )
}

fn scan_tunnel_ranges(
    bounds: &[Bounds],
    [a, b]: [usize; 2],
    minimum_span: f64,
    excluded: impl Fn(usize) -> bool,
    mut guard: Option<(Option<Frames<'_>>, &mut IndexWork<'_>)>,
) -> Result<Option<TunnelRanges>, IndexError> {
    let mut found = None;
    for axis in [Axis::Horizontal, Axis::Vertical] {
        if let Some((_, work)) = &mut guard {
            work.step()?;
        }
        let [first, a_cross] = axis.axes(&bounds[a]);
        let [second, b_cross] = axis.axes(&bounds[b]);
        let overlap = Span {
            start: a_cross.start.max(b_cross.start),
            end: a_cross.end.min(b_cross.end),
        };
        if overlap.start <= overlap.end {
            found = Some((axis, first, second, overlap));
            break;
        }
    }
    let Some((axis, first, second, overlap)) = found else {
        return Ok(None);
    };
    if let Some((_, work)) = &mut guard {
        work.step()?;
    }
    let mut ranges = vec![overlap];
    for (index, other) in bounds.iter().enumerate() {
        if let Some((_, work)) = &mut guard {
            work.step()?;
        }
        if index == a || index == b || excluded(index) {
            continue;
        }
        if let Some((frames, work)) = &mut guard {
            let mut skip = false;
            for (descendant, ancestor) in [(index, a), (a, index), (index, b), (b, index)] {
                skip |= is_descendant(descendant, ancestor, *frames, work)?;
            }
            if skip {
                continue;
            }
        }
        let [along, across] = axis.axes(other);
        let entirely_between = along.start >= first.end && along.end <= second.start
            || along.start >= second.end && along.end <= first.start;
        if entirely_between && across.start <= overlap.start && across.end >= overlap.end {
            return Ok(None);
        }
        if first.start.min(second.start) < along.start
            && along.start < first.start.max(second.start)
        {
            let mut available = Vec::new();
            for range in ranges {
                if let Some((_, work)) = &mut guard {
                    work.step()?;
                }
                available.extend(subtract_obstacle(range, across).into_iter().flatten());
            }
            if let Some((_, work)) = &mut guard {
                work.check()?;
                work.steps(available.len() as u64)?;
            }
            available.retain(|range| range.end - range.start >= minimum_span);
            ranges = available;
        }
    }
    Ok(Some((axis, first, second, ranges)))
}

fn subtract_obstacle(range: Span, obstacle: Span) -> [Option<Span>; 2] {
    if obstacle.end <= range.start || obstacle.start >= range.end {
        return [Some(range), None];
    }
    [
        (obstacle.start > range.start).then_some(Span {
            start: range.start,
            end: obstacle.start,
        }),
        (obstacle.end < range.end).then_some(Span {
            start: obstacle.end,
            end: range.end,
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeGeometry;
    use crate::ovg_seed::rectangular_visibility_seed;

    fn tunnel_points(bounds: &[Bounds], count: usize) -> Vec<[Point; 2]> {
        prepare_tunnels(
            bounds,
            &vec![[0, 1]; count],
            TunnelScope::default(),
            &mut IndexWork::default(),
        )
        .unwrap()
        .into_iter()
        .map(|tunnel| tunnel.points)
        .collect()
    }

    fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Bounds {
        Bounds {
            left: x,
            right: x + width,
            top: y,
            bottom: y + height,
        }
    }

    #[test]
    fn tunnel_simple() {
        let a = rectangle(0.0, 0.0, 100.0, 100.0);
        let b = rectangle(300.0, 0.0, 100.0, 100.0);
        let [from, to] = tunnel_points(&[a, b], 1)[0];
        assert_eq!(from, Point { x: 100.0, y: 50.0 });
        assert_eq!(to, Point { x: 300.0, y: 50.0 });
        let mut graph = TunnelVisibility {
            vertices: Vec::new(),
            ports_by_node: vec![Vec::new(), Vec::new()],
            tunnel_links: Vec::new(),
        };
        let mut occupied = HashMap::new();
        for (node, point) in [from, to].into_iter().enumerate() {
            let index = add_endpoint(
                &mut graph,
                &mut occupied,
                node,
                point,
                &mut IndexWork::default(),
            )
            .unwrap();
            assert_eq!(
                graph.vertices[index].owners,
                [PortOwner {
                    node,
                    sides: 0,
                    center: false
                }]
            );
        }
        let a = rectangle(0.0, 0.0, 100.0, 100.0);
        let b = rectangle(300.0, 300.0, 100.0, 100.0);
        assert!(tunnel_points(&[a, b], 1).is_empty());
    }

    #[test]
    fn tunnel_obscured() {
        for (blocker_y, count) in [(0.0, 0), (1.0, 0), (SPACING + 1.0, 1), (-90.0, 1)] {
            let nodes = [
                rectangle(0.0, 0.0, 100.0, 100.0),
                rectangle(500.0, 0.0, 100.0, 100.0),
                rectangle(300.0, blocker_y, 100.0, 100.0),
            ];
            assert_eq!(tunnel_points(&nodes, 1).len(), count);
        }
    }

    #[test]
    fn tunnel_multiple() {
        let mut nodes = vec![
            rectangle(0.0, 0.0, 1000.0, 1000.0),
            rectangle(5000.0, 0.0, 1000.0, 1000.0),
        ];
        let count = |nodes: &[Bounds]| tunnel_points(nodes, 3).len();
        assert_eq!(count(&nodes), 3);
        nodes[1] = rectangle(5000.0, 1000.0 - 2.0 * SPACING, 1000.0, 1000.0);
        assert_eq!(count(&nodes), 2);
        nodes[1] = rectangle(5000.0, 0.0, 1000.0, 1000.0);
        nodes.push(rectangle(3000.0, SPACING, 1000.0, 1000.0 - 2.0 * SPACING));
        assert_eq!(count(&nodes), 2);
        nodes.push(rectangle(3000.0, 0.0, 1000.0, SPACING));
        assert_eq!(count(&nodes), 1);
    }

    #[test]
    fn tunnel_keeps_existing_port_directions() {
        let nodes = [0.0, 300.0].map(|x| NodeGeometry {
            id: String::new(),
            x,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        });
        let seed = rectangular_visibility_seed(&nodes).unwrap();
        let bounds = [0.0, 300.0].map(|x| rectangle(x, 0.0, 100.0, 100.0));
        let expected = [seed.ports_by_node[0][10], seed.ports_by_node[1][4]];
        let graph = add(
            seed,
            &bounds,
            &[[0, 1]],
            TunnelScope::default(),
            &mut IndexWork::default(),
        )
        .unwrap();
        assert_eq!(graph.tunnel_links, [expected]);
        for (node, side) in [8, 2].into_iter().enumerate() {
            let port = graph.ports_by_node[node][12];
            assert_eq!(port, expected[node]);
            assert_eq!(
                graph.vertices[port].owners,
                [PortOwner {
                    node,
                    sides: side,
                    center: true
                }]
            );
        }
    }
}
