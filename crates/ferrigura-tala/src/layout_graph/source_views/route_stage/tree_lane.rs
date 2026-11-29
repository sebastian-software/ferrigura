// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,tree_routes,coordinator}.go.

use std::collections::{HashMap, HashSet};

use super::ovg::{OvgResource, SourceOvgBuild};
use super::{GraphArena, SourceRouteGuard, ViewId};
use crate::layout_graph::{Direction, source_views::TreeId};
use crate::{Error, Point};

pub(super) mod annotation;
mod membership;
mod path;
pub(super) use path::tree_midpoints;
mod ports;
#[cfg(test)]
mod tests;

/// Shared canonical OVG positions and ordered port memberships. Visibility
/// construction owns the point index and route search owns the linked edges.
pub(crate) trait TreeVisibility {
    fn point(&self, vertex: usize) -> Point;
    fn vertex_at(&self, point: Point) -> Option<usize>;
    fn insert_vertex(&mut self, point: Point) -> usize;
    fn ports(&self, node: usize) -> &[usize];
    fn center(&self, node: usize) -> Option<usize>;
    fn has_port_owner(&self, vertex: usize, node: usize) -> bool;
    fn port_owners(&self, vertex: usize) -> impl Iterator<Item = usize>;
    fn neighbors(&self, vertex: usize) -> impl Iterator<Item = usize>;
    fn add_tree_port(&mut self, node: usize, vertex: usize, side: Direction);
}

#[derive(Debug, PartialEq)]
pub(crate) struct SourceTreeRoute {
    pub(crate) node: usize,
    pub(crate) edge: usize,
    pub(crate) vertices: Vec<usize>,
    pub(crate) from_port: Point,
    pub(crate) to_port: Point,
    pub(crate) parent_annotation: Option<usize>,
}

type PortArrowheads<'a> = HashMap<usize, HashSet<&'a str>>;

impl GraphArena {
    /// Adds S-bend vertices and canonical child ports in live arena node order.
    pub(crate) fn add_source_tree_vertices(
        &self,
        view: ViewId,
        visibility: &mut impl TreeVisibility,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let mut parent_arrows = PortArrowheads::new();
        for &node in &self.view(view).nodes {
            work.step(stage)?;
            let Some(tree) = self
                .node_to_tree(view)
                .and_then(|index| index.get(&node))
                .copied()
            else {
                continue;
            };
            let path =
                self.source_tree_path(tree, visibility, &parent_arrows, Some((work, stage)))?;
            for midpoint in [path.source_midpoint, path.target_midpoint] {
                canonicalize(visibility, midpoint, work, stage)?;
            }
            let child = if path.child_is_source {
                path.source
            } else {
                path.target
            };
            let child = canonicalize(visibility, child.point(visibility), work, stage)?;
            if !visibility.has_port_owner(child, node) {
                visibility.add_tree_port(node, child, opposite(path.parent_orientation));
            }
            let parent = if path.child_is_source {
                path.target
            } else {
                path.source
            };
            let parent = parent.vertex().ok_or(Error::InvalidGraph)?;
            let arrow = self.tree_arrowhead(path.edge, usize::from(path.child_is_source));
            parent_arrows.entry(parent).or_default().insert(arrow);
        }
        work.check()
    }

    /// Produces only the original stock tree routes. Attached root connectors
    /// and failed S walks remain available to ordinary edge routing.
    pub(crate) fn source_tree_routes(
        &self,
        view: ViewId,
        visibility: &impl TreeVisibility,
    ) -> Result<Vec<SourceTreeRoute>, Error> {
        let internal = self.source_internal_tree_edges(view)?;
        let fixed = self.source_add_isolated_tree_edges(view, internal)?;
        let mut arrows = PortArrowheads::new();
        let mut routes = Vec::new();
        for &node in &self.view(view).nodes {
            let Some(tree) = self
                .node_to_tree(view)
                .and_then(|index| index.get(&node))
                .copied()
            else {
                continue;
            };
            let Some(edge) = self.tree_records[tree.0].sentinel_edge else {
                continue;
            };
            if !fixed.contains(&edge) {
                continue;
            }
            let path = self.source_tree_path(tree, visibility, &arrows, None)?;
            let Some(route) = self.source_route_sentinel(node, &path, visibility)? else {
                continue;
            };
            let [source, target] = [route.vertices[1], route.vertices[route.vertices.len() - 2]];
            arrows
                .entry(source)
                .or_default()
                .insert(self.tree_arrowhead(edge, 0));
            arrows
                .entry(target)
                .or_default()
                .insert(self.tree_arrowhead(edge, 1));
            routes.push(route);
        }
        Ok(routes)
    }

    fn tree_arrowhead(&self, edge: usize, side: usize) -> &str {
        if let Some(heads) = self.edge_arrowheads.get(&edge) {
            return &heads[side];
        }
        let edge = &self.ordered_graph.edges[edge];
        if [edge.source_arrow, edge.target_arrow][side] {
            "triangle"
        } else {
            "none"
        }
    }
}

fn canonicalize(
    visibility: &mut impl TreeVisibility,
    point: Point,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<usize, Error> {
    work.step(stage)?;
    if let Some(vertex) = visibility.vertex_at(point) {
        return Ok(vertex);
    }
    work.reserve(OvgResource::Nodes, 1)?;
    Ok(visibility.insert_vertex(point))
}

const fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Top => Direction::Bottom,
        Direction::Bottom => Direction::Top,
        Direction::Left => Direction::Right,
        Direction::Right => Direction::Left,
    }
}
