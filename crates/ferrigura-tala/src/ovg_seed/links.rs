// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ovg,ovg_fastpath,ovg_node,ovg_lines,tuning}.go.

use std::collections::{HashSet, VecDeque};

use crate::{NodeGeometry, Point};

use super::{
    Bounds, IndexError, IndexWork, LinkedVisibility, TunnelVisibility, Vertex, boundary::Frames,
};

const CLEARANCE: f64 = 30.0;

#[derive(Clone, Copy)]
enum Line {
    Horizontal,
    Vertical,
}

impl Line {
    fn coordinates(self, point: Point) -> [f64; 2] {
        match self {
            Self::Horizontal => [point.y, point.x],
            Self::Vertical => [point.x, point.y],
        }
    }

    fn obstacle_start(self, bounds: &Bounds) -> f64 {
        match self {
            Self::Horizontal => bounds.left,
            Self::Vertical => bounds.top,
        }
    }

    fn crosses(self, location: f64, bounds: &Bounds) -> bool {
        match self {
            Self::Horizontal => bounds.top <= location && location <= bounds.bottom,
            Self::Vertical => bounds.left <= location && location <= bounds.right,
        }
    }

    fn forward_sides(self) -> [u8; 2] {
        match self {
            Self::Horizontal => [8, 2],
            Self::Vertical => [4, 1],
        }
    }
}

pub(super) fn connect(
    seed: TunnelVisibility,
    bounds: &[Bounds],
    nodes: &[NodeGeometry],
    work: &mut IndexWork<'_>,
) -> Result<LinkedVisibility, IndexError> {
    connect_in_scope(seed, bounds, nodes, None, work)
}

pub(super) fn connect_in_scope(
    seed: TunnelVisibility,
    bounds: &[Bounds],
    nodes: &[NodeGeometry],
    frames: Option<Frames<'_>>,
    work: &mut IndexWork<'_>,
) -> Result<LinkedVisibility, IndexError> {
    work.check()?;
    if seed.ports_by_node.len() != nodes.len()
        || bounds.len() != nodes.len()
        || seed
            .ports_by_node
            .iter()
            .flatten()
            .chain(seed.tunnel_links.iter().flatten())
            .any(|&slot| slot >= seed.vertices.len())
    {
        return Err(IndexError::InvalidGeometry);
    }
    let mut graph = LinkedVisibility {
        vertices: seed.vertices,
        ports_by_node: seed.ports_by_node,
        centers_by_node: Vec::with_capacity(nodes.len()),
        tunnel_link_count: seed.tunnel_links.len(),
        links: seed.tunnel_links,
        near_port_owners: Vec::new(),
    };
    connect_adjacent(&mut graph, bounds, frames, work)?;
    connect_centers(&mut graph, nodes, work)?;
    remove_isolated(&mut graph, work)?;
    let mut owners = vec![Vec::new(); graph.vertices.len()];
    flag_near_ports(&graph, &mut owners, work)?;
    graph.near_port_owners = owners;
    // The source assigns final indexes last, after all graph mutations.
    work.steps(graph.vertices.len() as u64)?;
    Ok(graph)
}

pub(super) fn connect_adjacent(
    graph: &mut LinkedVisibility,
    bounds: &[Bounds],
    frames: Option<Frames<'_>>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    work.account_existing_links(graph.links.len())?;
    let tunnel_vertices: HashSet<_> = graph.links[..graph.tunnel_link_count]
        .iter()
        .flatten()
        .copied()
        .collect();
    let mut eligible = Vec::new();
    let mut horizontal = HashSet::new();
    let mut vertical = HashSet::new();
    for (index, node) in graph.vertices.iter().enumerate() {
        work.step()?;
        if tunnel_vertices.contains(&index) {
            continue;
        }
        if node.owners.is_empty() {
            work.check()?;
        } else {
            work.step()?;
        }
        let (x, y) = super::point_key(node.point);
        horizontal.insert(y);
        vertical.insert(x);
        eligible.push(index);
    }
    work.prepare_links(
        &mut graph.links,
        eligible.len(),
        horizontal.len(),
        vertical.len(),
    )?;
    for (line, count) in [
        (Line::Horizontal, horizontal.len()),
        (Line::Vertical, vertical.len()),
    ] {
        work.steps(count as u64)?;
        work.sort(count)?;
        connect_lines(graph, bounds, &eligible, line, frames, work)?;
    }
    Ok(())
}

fn connect_lines(
    graph: &mut LinkedVisibility,
    bounds: &[Bounds],
    eligible: &[usize],
    line: Line,
    frames: Option<Frames<'_>>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    let mut ordered = eligible.to_vec();
    let coords = |index: usize| line.coordinates(graph.vertices[index].point);
    ordered.sort_unstable_by(|&a, &b| {
        let [row_a, location_a] = coords(a);
        let [row_b, location_b] = coords(b);
        row_a
            .partial_cmp(&row_b)
            .unwrap()
            .then_with(|| location_a.partial_cmp(&location_b).unwrap())
    });
    let directions = line.forward_sides();
    let link_order = ordered.chunk_by(|&a, &b| coords(a)[0] == coords(b)[0]);
    for candidates in link_order {
        work.step()?;
        work.check()?;
        work.steps(bounds.len() as u64)?;
        let location = coords(candidates[0])[0];
        let mut obstacles: Vec<_> = bounds
            .iter()
            .enumerate()
            .filter(|(_, bound)| line.crosses(location, bound))
            .collect();
        work.sort(obstacles.len())?;
        work.sort(candidates.len())?;
        obstacles.sort_by(|(_, a), (_, b)| {
            line.obstacle_start(a)
                .partial_cmp(&line.obstacle_start(b))
                .unwrap()
        });
        let mut first_obstacle = 0;
        for segment in candidates.windows(2) {
            let [from, to] = [segment[0], segment[1]];
            let a = &graph.vertices[from];
            let b = &graph.vertices[to];
            let (away, pair_units) = ports_face_away(a, b, directions, frames);
            let mut units = 1 + pair_units;
            if away {
                work.steps(units)?;
                continue;
            }
            let mut clear = true;
            let search_start = first_obstacle;
            for (offset, &(owner, obstacle)) in obstacles[search_start..].iter().enumerate() {
                units += 1;
                if line.obstacle_start(obstacle) > coords(to)[1] {
                    break;
                }
                let (first_faces, first_visits) = port_faces(graph, a, b, owner, directions[0]);
                let (last_faces, last_visits) = port_faces(graph, b, a, owner, directions[1]);
                units += first_visits + last_visits;
                if obstacle.blocks_axis_segment(a.point, b.point)
                    && !frames.is_some_and(|f| {
                        f.containers[owner]
                            && (contains_point(obstacle, a.point)
                                || contains_point(obstacle, b.point))
                    })
                    && !first_faces
                    && !last_faces
                {
                    clear = false;
                    break;
                }
                first_obstacle = search_start + offset;
            }
            work.steps(units)?;
            if clear {
                work.connect(&mut graph.links, [from, to])?;
            }
        }
    }
    Ok(())
}

fn contains_point(body: &Bounds, point: Point) -> bool {
    (body.left..=body.right).contains(&point.x) && (body.top..=body.bottom).contains(&point.y)
}

fn ports_face_away(
    a: &Vertex,
    b: &Vertex,
    directions: [u8; 2],
    frames: Option<Frames<'_>>,
) -> (bool, u64) {
    if a.owners.is_empty() || b.owners.is_empty() {
        return (false, 0);
    }
    let mut units = 0;
    for first in &a.owners {
        units += 1;
        for second in &b.owners {
            units += 1;
            if first.node == second.node {
                return (false, units);
            }
            let (first_below, first_visits) = ancestry(frames, first.node, second.node);
            let (second_below, second_visits) = ancestry(frames, second.node, first.node);
            units += first_visits + second_visits;
            if first_below
                || second_below
                || first.sides & directions[0] != 0 && second.sides & directions[1] != 0
            {
                return (false, units);
            }
        }
    }
    (true, units)
}

fn ancestry(frames: Option<Frames<'_>>, owner: usize, ancestor: usize) -> (bool, u64) {
    let Some(frames) = frames else {
        return (owner == ancestor, 1);
    };
    let mut units = 0;
    for node in frames.ancestors(owner) {
        units += 1;
        if node == ancestor {
            return (true, units);
        }
    }
    (false, units)
}

fn port_faces(
    graph: &LinkedVisibility,
    from: &Vertex,
    to: &Vertex,
    owner: usize,
    side: u8,
) -> (bool, u64) {
    // Go only scans the obstacle's port list when the ray leaves an endpoint
    // in one of that obstacle's directions. Other directions cost no scan.
    if !from
        .owners
        .iter()
        .any(|metadata| metadata.node == owner && metadata.sides & side != 0)
    {
        return (false, 0);
    }
    let mut visited = 0;
    for &port in &graph.ports_by_node[owner] {
        visited += 1;
        let point = graph.vertices[port].point;
        if point == from.point || point == to.point {
            return (true, visited);
        }
    }
    (false, visited)
}

fn connect_centers(
    graph: &mut LinkedVisibility,
    nodes: &[NodeGeometry],
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    for (node, geometry) in nodes.iter().enumerate() {
        work.step()?;
        work.step()?; // newCandidateNode
        work.step()?; // addNodeUnchecked
        work.reserve_node()?;
        let index = graph.vertices.len();
        graph.vertices.push(Vertex {
            point: Point {
                x: geometry.x + geometry.width / 2.0,
                y: geometry.y + geometry.height / 2.0,
            },
            owners: Vec::new(),
        });
        graph.centers_by_node.push(index);
        for &port in &graph.ports_by_node[node] {
            work.connect(&mut graph.links, [index, port])?;
        }
    }
    work.check()
}

pub(super) fn remove_isolated(
    graph: &mut LinkedVisibility,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    work.steps(graph.vertices.len() as u64)?;
    let mut connected = vec![false; graph.vertices.len()];
    for &index in graph.links.iter().flatten() {
        connected[index] = true;
    }
    let mut remap = vec![usize::MAX; graph.vertices.len()];
    let mut count = 0;
    for (old, present) in connected.iter().copied().enumerate() {
        if present {
            remap[old] = count;
            count += 1;
        }
    }
    let mut indices = connected.into_iter();
    graph.vertices.retain(|_| indices.next().unwrap());
    for index in graph
        .links
        .iter_mut()
        .flatten()
        .chain(graph.ports_by_node.iter_mut().flatten())
        .chain(&mut graph.centers_by_node)
    {
        *index = remap[*index];
    }
    work.check()
}

pub(super) fn flag_near_ports(
    graph: &LinkedVisibility,
    owners: &mut [Vec<usize>],
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    let mut adjacent: Vec<Vec<usize>> = vec![Vec::new(); graph.vertices.len()];
    for &[a, b] in &graph.links {
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    for (owner, ports) in graph.ports_by_node.iter().enumerate() {
        if ports.is_empty() {
            continue;
        }
        work.step()?;
        for &port in ports {
            work.step()?;
            let mut seen = HashSet::from([port]);
            let mut queue = VecDeque::new();
            let origin = graph.vertices[port].point;
            let aligned = |index: usize| {
                let point = graph.vertices[index].point;
                point.x == origin.x || point.y == origin.y
            };
            for &index in &adjacent[port] {
                work.step()?;
                if aligned(index) {
                    queue.push_back(index);
                }
            }
            while let Some(index) = queue.pop_front() {
                work.step()?;
                if !seen.insert(index) {
                    continue;
                }
                let vertex = &graph.vertices[index];
                if !vertex.owners.iter().any(|metadata| metadata.node == owner) {
                    if (vertex.point.x - origin.x).abs() >= CLEARANCE
                        || (vertex.point.y - origin.y).abs() >= CLEARANCE
                    {
                        continue;
                    }
                    if owners[index].last() != Some(&owner) {
                        owners[index].push(owner);
                    }
                }
                for &next in &adjacent[index] {
                    work.step()?;
                    if aligned(next) {
                        queue.push_back(next);
                    }
                }
            }
        }
    }
    work.check()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_isolated_visibility_vertices_without_reordering_the_connected_pair() {
        let original = [
            Point { x: 1.0, y: 2.0 },
            Point { x: 5.0, y: 10.0 },
            Point { x: 7.0, y: 11.0 },
        ];
        let mut graph = LinkedVisibility {
            vertices: original
                .into_iter()
                .map(|point| Vertex {
                    point,
                    owners: Vec::new(),
                })
                .collect(),
            ports_by_node: Vec::new(),
            centers_by_node: Vec::new(),
            links: vec![[0, 1]],
            tunnel_link_count: 0,
            near_port_owners: Vec::new(),
        };
        remove_isolated(&mut graph, &mut IndexWork::default()).unwrap();
        assert_eq!(graph.vertices.len(), 2);
        assert_eq!(graph.vertices[0].point, original[0]);
        assert_eq!(graph.vertices[1].point, original[1]);
        assert_eq!(graph.links, [[0, 1]]);
    }
}
