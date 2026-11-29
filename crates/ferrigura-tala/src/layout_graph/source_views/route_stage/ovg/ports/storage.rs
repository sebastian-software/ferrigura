// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_node,ovg_edge}.go.

use std::collections::HashSet;

use super::SourceOvg;
use crate::Point;
use crate::layout_graph::Direction;
use crate::layout_graph::source_views::route_stage::{
    ovg::post_sweep::PostSweepVisibility, tree_lane::TreeVisibility,
};
use crate::ovg_seed::{Vertex, point_key};

#[derive(Default)]
pub(crate) struct SourceVertexState {
    pub(crate) adjacency: Vec<usize>,
    pub(crate) center: bool,
    pub(crate) tunnel: bool,
    pub(crate) container: Option<usize>,
    pub(crate) near: HashSet<usize>,
    pub(crate) index: usize,
}

impl SourceVertexState {
    fn add_edge(&mut self, edge: usize) {
        if self.adjacency.capacity() == 0 {
            self.adjacency.reserve_exact(4);
        }
        self.adjacency.push(edge);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SourceOvgEdge {
    pub(crate) ends: [usize; 2],
    pub(crate) distance: f64,
}

impl SourceOvg {
    pub(super) fn store_vertex(&mut self, point: Point, center: bool) -> usize {
        let slot = self.vertices.len();
        self.vertices.push(Vertex {
            point,
            owners: Vec::new(),
        });
        self.states.push(SourceVertexState {
            center,
            ..Default::default()
        });
        slot
    }

    pub(super) fn activate(&mut self, slot: usize) {
        self.active.push(slot);
        self.index_point(slot);
    }

    pub(crate) fn reindex_occupied(&mut self) {
        self.occupied.clear();
        for index in 0..self.active.len() {
            self.index_point(self.active[index]);
        }
    }

    fn index_point(&mut self, slot: usize) {
        let point = self.point(slot);
        if !point.x.is_nan() && !point.y.is_nan() {
            self.occupied.insert(point_key(point), slot);
        }
    }

    /// Records one already charged source link. Slot identity survives later
    /// active-row compaction, and a point link belongs to the vertical index.
    pub(crate) fn connect_charged(&mut self, from: usize, to: usize, distance: f64) {
        let slot = self.edges.len();
        self.edges.push(SourceOvgEdge {
            ends: [from, to],
            distance,
        });
        self.states[from].add_edge(slot);
        self.states[to].add_edge(slot);
        let first = self.point(from);
        let second = self.point(to);
        let (x, y) = point_key(first);
        if first.x == second.x {
            self.vertical.entry(x).or_default().push(slot);
        } else if first.y == second.y {
            self.horizontal.entry(y).or_default().push(slot);
        }
    }
}

impl TreeVisibility for SourceOvg {
    fn point(&self, vertex: usize) -> Point {
        self.vertices[vertex].point
    }

    fn vertex_at(&self, point: Point) -> Option<usize> {
        if point.x.is_nan() || point.y.is_nan() {
            return None;
        }
        self.occupied.get(&point_key(point)).copied()
    }

    fn insert_vertex(&mut self, point: Point) -> usize {
        let vertex = self.store_vertex(point, false);
        self.activate(vertex);
        vertex
    }

    fn ports(&self, node: usize) -> &[usize] {
        self.ports.get(&node).map_or(&[], Vec::as_slice)
    }

    fn center(&self, node: usize) -> Option<usize> {
        self.centers.get(&node).copied()
    }

    fn has_port_owner(&self, vertex: usize, node: usize) -> bool {
        self.vertices[vertex]
            .owners
            .iter()
            .any(|owner| owner.node == node)
    }

    fn port_owners(&self, vertex: usize) -> impl Iterator<Item = usize> {
        self.vertices[vertex].owners.iter().map(|owner| owner.node)
    }

    fn neighbors(&self, vertex: usize) -> impl Iterator<Item = usize> {
        self.states[vertex].adjacency.iter().map(move |&edge| {
            let [from, to] = self.edges[edge].ends;
            if from == vertex { to } else { from }
        })
    }

    fn add_tree_port(&mut self, node: usize, vertex: usize, direction: Direction) {
        let side = match direction {
            Direction::Top => 1,
            Direction::Left => 2,
            Direction::Bottom => 4,
            Direction::Right => 8,
        };
        self.ports.entry(node).or_default().push(vertex);
        Self::add_owner(&mut self.vertices[vertex], node, side);
    }
}

impl PostSweepVisibility for SourceOvg {
    fn inside_nodes(&self) -> &[usize] {
        &self.inside
    }

    fn active_vertices(&self) -> &[usize] {
        &self.active
    }

    fn owners_with_port_rows(&self) -> impl Iterator<Item = usize> {
        self.ports.keys().copied()
    }

    fn is_node_center(&self, vertex: usize) -> bool {
        self.states[vertex].center
    }

    fn register_center(&mut self, node: usize, point: Point, visible: bool) -> usize {
        let vertex = self.store_vertex(point, visible);
        self.centers.insert(node, vertex);
        vertex
    }

    fn activate_center(&mut self, vertex: usize) {
        self.activate(vertex);
    }

    fn connect_post_sweep_vertices(&mut self, from: usize, to: usize, distance: f64) {
        self.connect_charged(from, to, distance);
    }

    fn retain_active_vertices(&mut self, kept: &[usize]) {
        self.active.clear();
        self.active.extend_from_slice(kept);
    }

    fn set_vertex_container(&mut self, vertex: usize, container: usize) {
        self.states[vertex].container = Some(container);
    }

    fn flag_vertex_near_port(&mut self, vertex: usize, owner: usize) {
        self.states[vertex].near.insert(owner);
    }

    fn set_vertex_index(&mut self, vertex: usize, index: usize) {
        self.states[vertex].index = index;
    }
}

impl crate::ovg_seed::search::SearchVisibility for SourceOvg {
    fn vertex_count(&self) -> usize {
        self.active.len()
    }

    fn point(&self, index: usize) -> Point {
        self.vertices[self.active[index]].point
    }

    fn incidents(
        &self,
        index: usize,
    ) -> impl Iterator<Item = crate::ovg_seed::slingshot::Incident> {
        let from = self.active[index];
        self.states[from].adjacency.iter().map(move |&link| {
            let [a, b] = self.edges[link].ends;
            let neighbor = if a == from { b } else { a };
            crate::ovg_seed::slingshot::Incident {
                link,
                neighbor: self.states[neighbor].index,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_ovg_node_add_edge_appends_only_to_the_receiving_endpoint() {
        let mut ovg = SourceOvg::new(Vec::new());
        let from = ovg.insert_vertex(Point { x: 0.0, y: 0.0 });
        let to = ovg.insert_vertex(Point { x: 1.0, y: 1.0 });
        let edge = ovg.edges.len();
        ovg.edges.push(SourceOvgEdge {
            ends: [from, to],
            distance: 0.0,
        });

        ovg.states[from].add_edge(edge);

        assert_eq!(ovg.states[from].adjacency, [edge]);
        assert!(ovg.states[to].adjacency.is_empty());
        assert_eq!(ovg.neighbors(from).collect::<Vec<_>>(), [to]);
        assert_eq!(ovg.neighbors(to).count(), 0);
        assert_eq!(ovg.states[from].adjacency.capacity(), 4);
        assert_eq!(ovg.states[to].adjacency.capacity(), 0);
    }
}
