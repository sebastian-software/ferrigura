// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_node,ovg_resource}.go.

use std::collections::{HashMap, HashSet};

use super::intersections::FixedOverlapEntry;
use super::{OvgResource, SourceOvgBuild, SourceRouteGuard};
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::ovg_seed::{D2ShapeKind, PortOwner, Vertex, point_key};
use crate::{Error, Point};

pub(crate) mod proof;

/// Ordered, coordinate-interned vertices of one visibility graph.
pub(crate) struct SourceOvg {
    pub(crate) inside: Vec<usize>,
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) ports: HashMap<usize, Vec<usize>>,
    pub(super) fixed_overlaps: Vec<FixedOverlapEntry>,
    occupied: HashMap<(u64, u64), usize>,
}

impl SourceOvg {
    pub(crate) fn new(inside: Vec<usize>) -> Self {
        Self {
            inside,
            vertices: Vec::new(),
            ports: HashMap::new(),
            fixed_overlaps: Vec::new(),
            occupied: HashMap::new(),
        }
    }

    pub(crate) fn add_ports(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let mut skip = HashSet::new();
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
        let index = self.vertices.len();
        self.vertices.push(Vertex {
            point,
            owners: Vec::new(),
        });
        if indexable {
            self.occupied.insert(key, index);
        }
        Ok(index)
    }

    fn add_owner(vertex: &mut Vertex, node: usize, direction: u8) {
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
