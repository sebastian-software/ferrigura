// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_resource}.go.

use crate::fast_hash::{FastBuildHasher, FastHashSet};
use crate::geometry::source_mul_add;

use std::collections::VecDeque;

use super::super::{GraphArena, ViewId, tree_lane::TreeVisibility};
use super::{OvgResource, SourceOvgBuild, SourceRouteGuard, source_ovg_distance};
use crate::layout_graph::source_views::scope_order::ContainerWalkEvent;
use crate::{Error, Point};

const NODE_PROXIMITY_THRESHOLD: f64 = 30.0;

/// The post-sweep passes preserve vertex identity even when an active vertex
/// row is shortened or its coordinate index is rebound to a fresh center.
pub(crate) trait PostSweepVisibility: TreeVisibility {
    fn inside_nodes(&self) -> &[usize];
    fn active_vertices(&self) -> &[usize];
    fn owners_with_port_rows(&self) -> impl Iterator<Item = usize>;
    fn is_node_center(&self, vertex: usize) -> bool;
    fn register_center(&mut self, node: usize, point: Point, visible: bool) -> usize;
    fn activate_center(&mut self, vertex: usize);
    fn connect_post_sweep_vertices(&mut self, from: usize, to: usize, distance: f64);
    fn retain_active_vertices(&mut self, kept: &[usize]);
    fn set_vertex_container(&mut self, vertex: usize, container: usize);
    fn flag_vertex_near_port(&mut self, vertex: usize, owner: usize);
    fn set_vertex_index(&mut self, vertex: usize, index: usize);
}

impl GraphArena {
    /// Runs the source stages after all sweep links have been inserted.
    pub(crate) fn finalize_source_ovg(
        &self,
        view: ViewId,
        visibility: &mut impl PostSweepVisibility,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        self.connect_source_ports_to_centers(visibility, work, stage)?;
        remove_source_isolated_vertices(visibility, work, stage)?;
        self.map_source_vertices_to_containers(view, visibility, work, stage)?;
        flag_source_vertices_near_ports(visibility, work, stage)?;
        for index in 0..visibility.active_vertices().len() {
            work.step(stage)?;
            let vertex = visibility.active_vertices()[index];
            visibility.set_vertex_index(vertex, index);
        }
        Ok(())
    }

    fn connect_source_ports_to_centers(
        &self,
        visibility: &mut impl PostSweepVisibility,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        for index in 0..visibility.inside_nodes().len() {
            work.step(stage)?;
            let node = visibility.inside_nodes()[index];
            let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
            work.step(stage)?;
            let center = Point {
                x: source_mul_add(body.width, 0.5, body.x),
                y: source_mul_add(body.height, 0.5, body.y),
            };
            let center_slot =
                visibility.register_center(node, center, !self.node_state[node].invisible);
            work.step(stage)?;
            work.reserve(OvgResource::Nodes, 1)?;
            visibility.activate_center(center_slot);
            for port_index in 0..visibility.ports(node).len() {
                work.step(stage)?;
                let port = visibility.ports(node)[port_index];
                if !valid_center_connection(visibility, center_slot, port) {
                    continue;
                }
                work.reserve(OvgResource::Edges, 1)?;
                let distance = source_ovg_distance(center, visibility.point(port));
                visibility.connect_post_sweep_vertices(center_slot, port, distance);
            }
        }
        work.check()
    }

    pub(super) fn map_source_vertices_to_containers(
        &self,
        view: ViewId,
        visibility: &mut impl PostSweepVisibility,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let containers = self.container_rdfs_order_observed(view, None, |event| match event {
            ContainerWalkEvent::Step => work.step(stage),
            ContainerWalkEvent::Check => work.check(),
        })?;
        for index in 0..visibility.active_vertices().len() {
            work.step(stage)?;
            let vertex = visibility.active_vertices()[index];
            let point = visibility.point(vertex);
            for &container in &containers {
                work.step(stage)?;
                let body = self.node_box(container)?.ok_or(Error::InvalidGraph)?;
                if body.x <= point.x
                    && point.x <= body.right()
                    && body.y <= point.y
                    && point.y <= body.bottom()
                {
                    visibility.set_vertex_container(vertex, container);
                    break;
                }
            }
        }
        Ok(())
    }
}

fn valid_center_connection(
    visibility: &impl PostSweepVisibility,
    first: usize,
    second: usize,
) -> bool {
    (!visibility.is_node_center(first) || visibility.port_owners(second).next().is_some())
        && (!visibility.is_node_center(second) || visibility.port_owners(first).next().is_some())
}

fn remove_source_isolated_vertices(
    visibility: &mut impl PostSweepVisibility,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<(), Error> {
    work.check()?;
    for _ in visibility.active_vertices() {
        work.step(stage)?;
    }
    let retained = visibility
        .active_vertices()
        .iter()
        .copied()
        .filter(|&vertex| visibility.neighbors(vertex).next().is_some())
        .collect::<Vec<_>>();
    visibility.retain_active_vertices(&retained);
    work.check()
}

pub(super) fn flag_source_vertices_near_ports(
    visibility: &mut impl PostSweepVisibility,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<(), Error> {
    work.check()?;
    let owners = visibility.owners_with_port_rows().collect::<Vec<_>>();
    for owner in owners {
        work.step(stage)?;
        for index in 0..visibility.ports(owner).len() {
            work.step(stage)?;
            let port = visibility.ports(owner)[index];
            let anchor = visibility.point(port);
            let mut seen = FastHashSet::with_capacity_and_hasher(5, FastBuildHasher);
            seen.insert(port);
            let mut pending = VecDeque::with_capacity(5);
            collect_aligned_neighbors(visibility, port, anchor, &mut pending, work, stage)?;
            while let Some(vertex) = pending.pop_front() {
                work.step(stage)?;
                if !seen.insert(vertex) {
                    continue;
                }
                if !visibility.has_port_owner(vertex, owner) {
                    let point = visibility.point(vertex);
                    if (point.y - anchor.y).abs() >= NODE_PROXIMITY_THRESHOLD
                        || (point.x - anchor.x).abs() >= NODE_PROXIMITY_THRESHOLD
                    {
                        continue;
                    }
                    visibility.flag_vertex_near_port(vertex, owner);
                }
                collect_aligned_neighbors(visibility, vertex, anchor, &mut pending, work, stage)?;
            }
        }
    }
    work.check()
}

fn collect_aligned_neighbors(
    visibility: &impl PostSweepVisibility,
    vertex: usize,
    anchor: Point,
    pending: &mut VecDeque<usize>,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<(), Error> {
    for adjacent in visibility.neighbors(vertex) {
        work.step(stage)?;
        let point = visibility.point(adjacent);
        if point.x == anchor.x || point.y == anchor.y {
            pending.push_back(adjacent);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
