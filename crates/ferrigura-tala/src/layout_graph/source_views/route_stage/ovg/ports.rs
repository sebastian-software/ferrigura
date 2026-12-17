// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_node,ovg_resource}.go.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use super::intersections::FixedOverlapEntry;
use super::{OvgResource, SourceOvgBuild, SourceRouteGuard};
use crate::fast_hash::{FastBuildHasher, FastHashMap};
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::{Error, Point};
use crate::{
    node_shape::D2ShapeKind,
    ovg_seed::{PortOwner, Vertex, point_key},
};

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) mod proof;
mod storage;
pub(crate) use storage::{SourceOvgEdge, SourceVertexState};

/// Ordered, coordinate-interned vertices of one visibility graph.
pub(crate) struct SourceOvg {
    pub(crate) inside: Vec<usize>,
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) ports: FastHashMap<usize, Vec<usize>>,
    pub(crate) active: Vec<usize>,
    pub(crate) centers: FastHashMap<usize, usize>,
    pub(crate) states: Vec<SourceVertexState>,
    pub(crate) edges: Vec<SourceOvgEdge>,
    pub(crate) vertical: FastHashMap<u64, Vec<usize>>,
    pub(crate) horizontal: FastHashMap<u64, Vec<usize>>,
    pub(super) fixed_overlap_cache: Mutex<Vec<FixedOverlapEntry>>,
    occupied: FastHashMap<(u64, u64), usize>,
}

impl SourceOvg {
    pub(crate) fn new(inside: Vec<usize>) -> Self {
        Self {
            inside,
            vertices: Vec::new(),
            ports: HashMap::with_hasher(FastBuildHasher),
            active: Vec::new(),
            centers: HashMap::with_hasher(FastBuildHasher),
            states: Vec::new(),
            edges: Vec::new(),
            vertical: HashMap::with_hasher(FastBuildHasher),
            horizontal: HashMap::with_hasher(FastBuildHasher),
            fixed_overlap_cache: Mutex::new(Vec::new()),
            occupied: HashMap::with_hasher(FastBuildHasher),
        }
    }

    pub(super) fn reserve_point_capacity(&mut self, additions: usize) {
        self.vertices.reserve(additions);
        self.states.reserve(additions);
        self.active.reserve(additions);
        self.occupied.reserve(additions);
    }

    pub(crate) fn add_ports(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let mut skip = HashSet::with_hasher(FastBuildHasher);
        for children in arena.containers(view).values() {
            work.step(stage)?;
            let mut has_edges = false;
            for &child in children {
                work.step(stage)?;
                if !arena.ordered_graph.nodes[child].incident_edges.is_empty() {
                    has_edges = true;
                    break;
                }
            }
            if !has_edges {
                for &child in children {
                    work.step(stage)?;
                    skip.insert(child);
                }
            }
        }
        for index in 0..self.inside.len() {
            let node = self.inside[index];
            work.step(stage)?;
            if skip.contains(&node) {
                continue;
            }
            let state = arena.node_state.get(node).ok_or(Error::InvalidGraph)?;
            let point = state.top_left.ok_or(Error::InvalidGraph)?;
            let body = &arena.ordered_graph.nodes[node];
            let shape = arena.source_shape_kind(node);
            let columns = if shape == D2ShapeKind::Table {
                u16::try_from(state.table_columns).map_err(|_| Error::WorkLimit)?
            } else {
                0
            };
            let (groups, centers) = shape.source_snap_ports(body.width, body.height, columns);
            self.ports.insert(node, Vec::with_capacity(12));
            for (side, group) in groups.into_iter().enumerate() {
                work.step(stage)?;
                for [x, y] in group.values() {
                    work.step(stage)?;
                    let port = self.add_point(
                        Point {
                            x: point.x + (body.width * x).round(),
                            y: point.y + (body.height * y).round(),
                        },
                        work,
                        stage,
                    )?;
                    Self::add_owner(&mut self.vertices[port], node, 1 << side);
                    self.ports
                        .get_mut(&node)
                        .expect("current port list")
                        .push(port);
                }
            }
            for &index in centers {
                work.step(stage)?;
                let vertex = &mut self.vertices[self.ports[&node][index]];
                if let Some(owner) = vertex.owners.iter_mut().find(|owner| owner.node == node) {
                    owner.center = true;
                }
            }
        }
        work.check()
    }

    pub(crate) fn add_point(
        &mut self,
        point: Point,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<usize, Error> {
        work.step(stage)?;
        let key = point_key(point);
        let indexable = !point.x.is_nan() && !point.y.is_nan();
        if indexable && let Some(&index) = self.occupied.get(&key) {
            return Ok(index);
        }
        work.reserve(OvgResource::Nodes, 1)?;
        let index = self.store_vertex(point, false);
        self.activate(index);
        Ok(index)
    }

    pub(crate) fn ordered_port_owners(&self, arena: &GraphArena) -> Vec<usize> {
        let mut owners: Vec<_> = self.ports.keys().copied().collect();
        owners.sort_by(|&first, &second| {
            let a = &arena.ordered_graph.nodes[first];
            let b = &arena.ordered_graph.nodes[second];
            let geometry = |slot: usize| {
                arena.node_state[slot]
                    .top_left
                    .unwrap_or(Point { x: 0.0, y: 0.0 })
            };
            let first_point = geometry(first);
            let second_point = geometry(second);
            a.id.cmp(&b.id)
                .then_with(|| go_float_order(first_point.x, second_point.x))
                .then_with(|| go_float_order(first_point.y, second_point.y))
                .then_with(|| go_float_order(a.width, b.width))
                .then_with(|| go_float_order(a.height, b.height))
        });
        owners
    }

    pub(crate) fn merge_ports(
        &mut self,
        arena: &GraphArena,
        other: &Self,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        // The source shares a port pointer with the child OVG if its point
        // was vacant. Only an independent canonical point needs a role merge.
        let mut shared = vec![false; other.vertices.len()];
        for owner in other.ordered_port_owners(arena) {
            let ports = &other.ports[&owner];
            work.reserve_work(stage, ports.len() as u64 + 1)?;
            let mut canonical = Vec::with_capacity(ports.len());
            for &slot in ports {
                let vertex = &other.vertices[slot];
                let old_len = self.vertices.len();
                let index = self.add_point(vertex.point, work, stage)?;
                if index == old_len {
                    shared[slot] = true;
                    self.vertices[index].owners = vertex.owners.iter().map(copy_owner).collect();
                } else if !shared[slot] {
                    for owner in &vertex.owners {
                        work.step(stage)?;
                        let vertices = &mut self.vertices[index].owners;
                        if let Some(existing) =
                            vertices.iter_mut().find(|entry| entry.node == owner.node)
                        {
                            existing.sides |= owner.sides;
                            existing.center |= owner.center;
                        } else {
                            vertices.push(copy_owner(owner));
                        }
                    }
                }
                canonical.push(index);
            }
            self.ports.insert(owner, canonical);
        }
        work.reserve_work(stage, other.inside.len() as u64)?;
        self.inside.extend_from_slice(&other.inside);
        work.check()
    }

    pub(crate) fn merge_non_ports(
        &mut self,
        other: &Self,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        for &slot in &other.active {
            work.step(stage)?;
            let vertex = &other.vertices[slot];
            if vertex.owners.is_empty() {
                self.add_point(vertex.point, work, stage)?;
            }
        }
        work.check()
    }

    pub(super) fn add_owner(vertex: &mut Vertex, node: usize, direction: u8) {
        if let Some(owner) = vertex.owners.iter_mut().find(|owner| owner.node == node) {
            owner.sides |= direction;
        } else {
            vertex.owners.push(PortOwner {
                node,
                sides: direction,
                center: false,
            });
        }
    }
}

fn copy_owner(owner: &PortOwner) -> PortOwner {
    PortOwner {
        node: owner.node,
        sides: owner.sides,
        center: owner.center,
    }
}

fn go_float_order(first: f64, second: f64) -> Ordering {
    first
        .partial_cmp(&second)
        .unwrap_or_else(|| second.is_nan().cmp(&first.is_nan()))
}
