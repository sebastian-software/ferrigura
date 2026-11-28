// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/routing/ovg_hierarchy.go.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::flat_search::RoutingCluster;
use super::index::ordered_port_owners;
use super::{
    Bounds, IndexBounds, IndexError, IndexWork, LinkedVisibility, PortIndex, PortOwner,
    ProximityIndex, Vertex, VisibilitySeed, add_guarded_point, add_intersections, boundary,
    cluster_bounds, compound_port_inventory, compound_tunnel_incidence, edge_points, links,
    point_key, ports_in_order, rectangle_bounds, tunnels,
};
use crate::{Error, NodeGeometry, Point};

const GRID: f64 = 20.0;

pub struct RankedVisibility<'a> {
    pub ids: &'a [i64],
    pub levels: &'a [Option<usize>],
    pub direction: Option<&'a str>,
    pub containers: &'a [bool],
    pub edges: &'a [[usize; 2]],
}

/// Builds the isolated rank-lane OVG of one rectangular hierarchy, before its
/// ports and other vertices are merged into the complete routing workspace.
///
/// # Errors
/// Rejects inconsistent rank data, invalid boxes or excessive OVG work.
pub fn rectangular_ranked_visibility_seed(
    nodes: &[NodeGeometry],
    topology: RankedVisibility<'_>,
) -> Result<VisibilitySeed, Error> {
    ranked_visibility_seed(nodes, topology, &mut IndexWork::default())
}

pub(super) fn ranked_visibility_seed(
    nodes: &[NodeGeometry],
    topology: RankedVisibility<'_>,
    work: &mut IndexWork<'_>,
) -> Result<VisibilitySeed, Error> {
    work.check().map_err(IndexError::layout_error)?;
    if topology.ids.len() != nodes.len()
        || topology.levels.len() != nodes.len()
        || topology.containers.len() != nodes.len()
        || topology.edges.len() > crate::MAX_EDGES
        || topology
            .edges
            .iter()
            .flatten()
            .any(|&slot| slot >= nodes.len())
        || nodes.len() > crate::MAX_NODES
    {
        return Err(Error::InvalidGraph);
    }
    if nodes.iter().any(|node| {
        [node.x, node.y, node.x + node.width, node.y + node.height]
            .into_iter()
            .any(|coordinate| !coordinate.is_finite() || coordinate.abs() > 100_000.0)
    }) {
        return Err(Error::InvalidGraph);
    }
    let transform = Transform::new(topology.direction)?;
    let mut members: Vec<_> = (0..nodes.len())
        .filter(|&node| topology.levels[node].is_some())
        .collect();
    if members.is_empty() {
        return Err(Error::InvalidGraph);
    }
    members.sort_unstable_by_key(|&node| topology.ids[node]);
    let mut seed = ports_in_order(nodes, members.iter().copied(), None, work)
        .map_err(IndexError::layout_error)?;
    let mut canonical = nodes.to_vec();
    for &owner in &members {
        transform.rectangle(&mut canonical[owner]);
    }
    for vertex in &mut seed.vertices {
        vertex.point = transform.point(vertex.point);
        for owner in &mut vertex.owners {
            owner.sides = transform.sides(owner.sides);
        }
    }
    let bounds = rectangle_bounds(&canonical)?;
    let scope = IndexBounds {
        bounds: &bounds,
        nearby: 0,
        containers: Some(topology.containers),
        entity_ids: Some(topology.ids),
    };
    add_intersections(&mut seed, scope, work).map_err(IndexError::layout_error)?;
    add_lanes(&mut seed, &bounds, &members, &topology, work)?;
    let extent = vertex_extent(&seed)?;
    let obstacles: Vec<_> = bounds
        .iter()
        .copied()
        .zip(topology.containers)
        .filter_map(|(body, &container)| (!container).then_some(body))
        .collect();
    boundary::add_ranked(&mut seed, &obstacles, extent, work).map_err(IndexError::layout_error)?;
    for vertex in &mut seed.vertices {
        vertex.point = transform.inverse_point(vertex.point);
        for owner in &mut vertex.owners {
            owner.sides = transform.inverse_sides(owner.sides);
        }
    }
    Ok(seed)
}

/// Builds the mixed ordered OVG, including its ordinary nodes and one ranked
/// group that supplies its own ports and lanes.
///
/// # Errors
/// Rejects inconsistent topology, malformed geometry or excessive work.
pub fn rectangular_ranked_compound_linked_visibility(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    incident: &[Vec<usize>],
    topology: RankedVisibility<'_>,
) -> Result<LinkedVisibility, Error> {
    rectangular_ranked_clustered_linked_visibility(nodes, parents, incident, topology, &[])
}

/// Builds mixed ranked visibility with the cluster bounds of its ordinary edges.
///
/// # Errors
/// Rejects inconsistent topology, malformed geometry or excessive work.
#[doc(hidden)]
pub fn rectangular_ranked_clustered_linked_visibility(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    incident: &[Vec<usize>],
    topology: RankedVisibility<'_>,
    clusters: &[RoutingCluster],
) -> Result<LinkedVisibility, Error> {
    let with_ports =
        compound_port_inventory(nodes.len(), parents, topology.containers, topology.edges)?;
    if incident.len() != nodes.len()
        || incident.iter().enumerate().any(|(owner, edges)| {
            edges.iter().any(|&slot| {
                !topology
                    .edges
                    .get(slot)
                    .is_some_and(|edge| edge.contains(&owner))
            })
        })
    {
        return Err(Error::InvalidGraph);
    }
    let bounds = rectangle_bounds(nodes)?;
    let mut work = IndexWork::default();
    let mut ordinary = ports_in_order(
        nodes,
        (0..nodes.len())
            .filter(|&node| with_ports[node] && topology.levels.get(node) == Some(&None)),
        None,
        &mut work,
    )
    .map_err(IndexError::layout_error)?;
    let hierarchy = ranked_visibility_seed(
        nodes,
        RankedVisibility {
            ids: topology.ids,
            levels: topology.levels,
            direction: topology.direction,
            containers: topology.containers,
            edges: topology.edges,
        },
        &mut work,
    )?;
    let scope = IndexBounds {
        bounds: &bounds,
        nearby: 0,
        containers: Some(topology.containers),
        entity_ids: Some(topology.ids),
    };
    merge_ports(&mut ordinary, &hierarchy, scope, &mut work).map_err(IndexError::layout_error)?;
    add_intersections(&mut ordinary, scope, &mut work).map_err(IndexError::layout_error)?;
    let mut occupied: HashSet<_> = ordinary
        .vertices
        .iter()
        .map(|vertex| point_key(vertex.point))
        .collect();
    for vertex in hierarchy
        .vertices
        .into_iter()
        .filter(|vertex| vertex.owners.is_empty())
    {
        work.step().map_err(IndexError::layout_error)?;
        add_guarded_point(
            &mut ordinary.vertices,
            &mut occupied,
            vertex.point,
            &mut work,
        )
        .map_err(IndexError::layout_error)?;
    }
    let ordinary_edges: Vec<_> = topology
        .edges
        .iter()
        .copied()
        .filter(|&[from, to]| topology.levels[from].is_none() || topology.levels[to].is_none())
        .collect();
    let grouped = cluster_bounds(&bounds, clusters)?;
    edge_points::add(&mut ordinary, scope, &ordinary_edges, &grouped, &mut work)
        .map_err(IndexError::layout_error)?;
    let frames = boundary::Frames {
        parents,
        containers: topology.containers,
    };
    boundary::add_in_scope(&mut ordinary, &bounds, 0, Some(frames), &[], &mut work)
        .map_err(IndexError::layout_error)?;
    let without_clusters = compound_tunnel_incidence(incident, topology.edges, &grouped);
    let tunnels = tunnels::add(
        ordinary,
        &bounds,
        topology.edges,
        super::TunnelScope {
            frames: Some(frames),
            incident: Some(without_clusters.as_deref().unwrap_or(incident)),
            ..super::TunnelScope::default()
        },
        &mut work,
    )
    .map_err(IndexError::layout_error)?;
    links::connect_in_scope(tunnels, &bounds, nodes, Some(frames), &mut work)
        .map_err(IndexError::layout_error)
}

pub(super) fn merge_ports(
    ordinary: &mut VisibilitySeed,
    hierarchy: &VisibilitySeed,
    scope: IndexBounds<'_>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    work.check()?;
    let mut occupied: HashMap<_, _> = ordinary
        .vertices
        .iter()
        .enumerate()
        .map(|(slot, vertex)| (point_key(vertex.point), slot))
        .collect();
    for owner in ordered_port_owners(hierarchy, scope) {
        work.add(hierarchy.ports_by_node[owner].len() as u64 + 1)?;
        for &port in &hierarchy.ports_by_node[owner] {
            let vertex = &hierarchy.vertices[port];
            work.step()?;
            let slot = match occupied.entry(point_key(vertex.point)) {
                std::collections::hash_map::Entry::Occupied(slot) => {
                    work.steps(vertex.owners.len() as u64)?;
                    *slot.get()
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    work.reserve_node()?;
                    let index = ordinary.vertices.len();
                    ordinary.vertices.push(Vertex {
                        point: vertex.point,
                        owners: Vec::new(),
                    });
                    slot.insert(index);
                    index
                }
            };
            for metadata in &vertex.owners {
                let roles = &mut ordinary.vertices[slot].owners;
                if let Some(previous) = roles.iter_mut().find(|role| role.node == metadata.node) {
                    previous.sides |= metadata.sides;
                    previous.center |= metadata.center;
                } else {
                    roles.push(PortOwner {
                        node: metadata.node,
                        sides: metadata.sides,
                        center: metadata.center,
                    });
                }
            }
            ordinary.ports_by_node[owner].push(slot);
        }
    }
    work.check()
}

fn add_lanes(
    seed: &mut VisibilitySeed,
    bounds: &[Bounds],
    members: &[usize],
    topology: &RankedVisibility<'_>,
    work: &mut IndexWork<'_>,
) -> Result<(), Error> {
    let mut levels = BTreeMap::<usize, Vec<usize>>::new();
    for &node in members {
        levels
            .entry(topology.levels[node].ok_or(Error::InvalidGraph)?)
            .or_default()
            .push(node);
    }
    let mut rows: Vec<_> = levels.into_values().collect();
    for row in &mut rows {
        row.sort_unstable_by(|&a, &b| {
            bounds[a]
                .left
                .partial_cmp(&bounds[b].left)
                .expect("finite rank")
                .then_with(|| topology.ids[a].cmp(&topology.ids[b]))
        });
    }
    let extent = vertex_extent(seed)?;
    let min_x = ((extent.left - GRID) / GRID).floor() * GRID;
    let width = ((extent.right - min_x) / GRID).ceil() * GRID;
    let max_x = min_x + width + GRID;
    if !min_x.is_finite() || !max_x.is_finite() || max_x - min_x > 100_000.0 {
        return Err(Error::WorkLimit);
    }
    let mut occupied: HashSet<_> = seed
        .vertices
        .iter()
        .map(|vertex| point_key(vertex.point))
        .collect();
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for pair in rows.windows(2) {
        let above = &pair[0];
        let below = &pair[1];
        let upper = above
            .iter()
            .map(|&node| bounds[node].bottom)
            .fold(f64::NEG_INFINITY, f64::max);
        let lower = below
            .iter()
            .map(|&node| bounds[node].top)
            .fold(f64::INFINITY, f64::min);
        let mut edge_count = 1_usize;
        for &node in below {
            for [from, to] in topology.edges.iter().copied() {
                let peer = if from == node {
                    to
                } else if to == node {
                    from
                } else {
                    continue;
                };
                if topology.levels[peer]
                    .zip(topology.levels[node])
                    .is_some_and(|(a, b)| a < b)
                {
                    edge_count += 1;
                }
            }
        }
        let distance = lower - upper;
        let number =
            f64::from(u32::try_from(edge_count).expect("bounded inputs")).min(distance / GRID);
        if number < 2.0 {
            continue;
        }
        let pitch = (distance / number).ceil().max(GRID);
        let mut y = lower;
        let mut gap_lines = Vec::new();
        for _ in 1..(number as usize) {
            work.step().map_err(IndexError::layout_error)?;
            y -= pitch;
            gap_lines.push(y);
            for x in [min_x, max_x] {
                add_guarded_point(&mut seed.vertices, &mut occupied, Point { x, y }, work)
                    .map_err(IndexError::layout_error)?;
            }
        }
        for &y in &gap_lines {
            for (row, side) in [(above, 4), (below, 1)] {
                for &node in row {
                    for point in ports(seed, node, side) {
                        add_guarded_point(
                            &mut seed.vertices,
                            &mut occupied,
                            Point { x: point.x, y },
                            work,
                        )
                        .map_err(IndexError::layout_error)?;
                    }
                }
            }
        }
        ys.extend(gap_lines);
    }
    for row in &rows {
        let mut x = min_x;
        let mut ni = 0;
        let mut node = row[ni];
        let mut side_ports = ports(seed, node, 2);
        let mut last = false;
        while x <= max_x {
            work.step().map_err(IndexError::layout_error)?;
            xs.push(x);
            for &port in &side_ports {
                add_guarded_point(
                    &mut seed.vertices,
                    &mut occupied,
                    Point { x, y: port.y },
                    work,
                )
                .map_err(IndexError::layout_error)?;
            }
            if !last && x >= bounds[node].left - GRID {
                x = (bounds[node].right / GRID).ceil() * GRID;
                side_ports = ports(seed, node, 8);
                last = ni + 1 == row.len();
                if !last {
                    ni += 1;
                    node = row[ni];
                    side_ports.extend(ports(seed, node, 2));
                }
            }
            x += GRID;
        }
    }
    xs.sort_unstable_by(f64::total_cmp);
    xs.dedup();
    ys.sort_unstable_by(f64::total_cmp);
    ys.dedup();
    let scope = IndexBounds {
        bounds,
        nearby: 0,
        containers: Some(topology.containers),
        entity_ids: Some(topology.ids),
    };
    work.reserve_intersections(xs.len(), ys.len())
        .map_err(IndexError::layout_error)?;
    let ports = PortIndex::new(seed, scope, true, work).map_err(IndexError::layout_error)?;
    let proximity = ProximityIndex::new(&xs, scope, work).map_err(IndexError::layout_error)?;
    for x in xs {
        for &y in &ys {
            let point = Point { x, y };
            if ports
                .too_close(point, work)
                .map_err(IndexError::layout_error)?
                || proximity
                    .near(bounds, point, work)
                    .map_err(IndexError::layout_error)?
                || !ports
                    .visible(seed, scope, point, 2, work)
                    .map_err(IndexError::layout_error)?
            {
                continue;
            }
            add_guarded_point(&mut seed.vertices, &mut occupied, point, work)
                .map_err(IndexError::layout_error)?;
        }
    }
    Ok(())
}

fn ports(seed: &VisibilitySeed, owner: usize, side: u8) -> Vec<Point> {
    let mut seen = HashSet::new();
    seed.ports_by_node[owner]
        .iter()
        .copied()
        .filter_map(|index| {
            let vertex = &seed.vertices[index];
            (seen.insert(index)
                && vertex
                    .owners
                    .iter()
                    .any(|port| port.node == owner && port.sides & side != 0))
            .then_some(vertex.point)
        })
        .collect()
}

fn vertex_extent(seed: &VisibilitySeed) -> Result<Bounds, Error> {
    let initial = seed.vertices.first().ok_or(Error::InvalidGraph)?.point;
    Ok(seed.vertices.iter().fold(
        Bounds {
            left: initial.x,
            right: initial.x,
            top: initial.y,
            bottom: initial.y,
        },
        |frame, vertex| Bounds {
            left: frame.left.min(vertex.point.x),
            right: frame.right.max(vertex.point.x),
            top: frame.top.min(vertex.point.y),
            bottom: frame.bottom.max(vertex.point.y),
        },
    ))
}

#[derive(Clone, Copy)]
struct Transform {
    horizontal: bool,
    reverse: bool,
}

impl Transform {
    fn new(direction: Option<&str>) -> Result<Self, Error> {
        match direction {
            Some("LR") => Ok(Self {
                horizontal: true,
                reverse: false,
            }),
            Some("RL") => Ok(Self {
                horizontal: true,
                reverse: true,
            }),
            Some("BT") => Ok(Self {
                horizontal: false,
                reverse: true,
            }),
            None | Some("" | "TB" | "TD") => Ok(Self {
                horizontal: false,
                reverse: false,
            }),
            _ => Err(Error::InvalidGraph),
        }
    }

    fn point(self, mut point: Point) -> Point {
        if self.reverse {
            if self.horizontal {
                point.x = -point.x;
            } else {
                point.y = -point.y;
            }
        }
        if self.horizontal {
            std::mem::swap(&mut point.x, &mut point.y);
        }
        point
    }

    fn inverse_point(self, mut point: Point) -> Point {
        if self.horizontal {
            std::mem::swap(&mut point.x, &mut point.y);
        }
        if self.reverse {
            if self.horizontal {
                point.x = -point.x;
            } else {
                point.y = -point.y;
            }
        }
        point
    }

    fn rectangle(self, node: &mut NodeGeometry) {
        let first = self.point(Point {
            x: node.x,
            y: node.y,
        });
        let second = self.point(Point {
            x: node.x + node.width,
            y: node.y + node.height,
        });
        node.x = first.x.min(second.x);
        node.y = first.y.min(second.y);
        if self.horizontal {
            std::mem::swap(&mut node.width, &mut node.height);
        }
    }

    fn sides(self, mut bits: u8) -> u8 {
        if self.reverse {
            bits = if self.horizontal {
                remap(bits, [1, 8, 4, 2])
            } else {
                remap(bits, [4, 2, 1, 8])
            };
        }
        if self.horizontal {
            bits = remap(bits, [2, 1, 8, 4]);
        }
        bits
    }

    fn inverse_sides(self, mut bits: u8) -> u8 {
        if self.horizontal {
            bits = remap(bits, [2, 1, 8, 4]);
        }
        if self.reverse {
            bits = if self.horizontal {
                remap(bits, [1, 8, 4, 2])
            } else {
                remap(bits, [4, 2, 1, 8])
            };
        }
        bits
    }
}

fn remap(flags: u8, target: [u8; 4]) -> u8 {
    [1, 2, 4, 8]
        .into_iter()
        .zip(target)
        .filter_map(|(bit, value)| (flags & bit != 0).then_some(value))
        .fold(0, |result, bit| result | bit)
}
