// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{tree_routes,coordinator,tuning}.go.

use super::{
    Direction, Error, GraphArena, OvgResource, Point, PortArrowheads, SourceOvgBuild,
    SourceRouteGuard, SourceTreeRoute, TreeId, TreeVisibility, opposite,
};
use crate::layout_graph::source_views::cluster_optimization::source_mul_add;
use crate::quality::Box;

const TREE_PARENT_SPACING: f64 = 100.0;
const ALIGNMENT_TOLERANCE: f64 = 10.0;
const END_OF_NODE_BUFFER: f64 = 5.0;

#[derive(Clone, Copy)]
pub(super) enum TreePort {
    Canonical(usize),
    Derived(Point),
}

impl TreePort {
    pub(super) fn point(self, visibility: &impl TreeVisibility) -> Point {
        match self {
            Self::Canonical(vertex) => visibility.point(vertex),
            Self::Derived(point) => point,
        }
    }

    pub(super) fn vertex(self) -> Option<usize> {
        match self {
            Self::Canonical(vertex) => Some(vertex),
            Self::Derived(_) => None,
        }
    }
}

pub(super) struct TreePath {
    pub(super) child_is_source: bool,
    pub(super) edge: usize,
    pub(super) parent: usize,
    pub(super) parent_orientation: Direction,
    pub(super) source: TreePort,
    pub(super) target: TreePort,
    pub(super) source_midpoint: Point,
    pub(super) target_midpoint: Point,
}

impl GraphArena {
    pub(super) fn source_tree_path(
        &self,
        tree: TreeId,
        visibility: &impl TreeVisibility,
        arrows: &PortArrowheads<'_>,
        mut work: Option<(&mut SourceOvgBuild<'_>, &mut SourceRouteGuard<'_>)>,
    ) -> Result<TreePath, Error> {
        step(&mut work)?;
        let tree = self.tree_records.get(tree.0).ok_or(Error::InvalidGraph)?;
        let edge_slot = tree.sentinel_edge.ok_or(Error::InvalidGraph)?;
        let edge = self
            .ordered_graph
            .edges
            .get(edge_slot)
            .ok_or(Error::InvalidGraph)?;
        let child = tree.node;
        let child_is_source = edge.from == child;
        let parent = if child_is_source { edge.to } else { edge.from };
        let direction = tree.orientation.ok_or(Error::InvalidGraph)?;
        let parent_slots = visibility.ports(parent);
        let child_slots = visibility.ports(child);
        let (parent_index, candidates) = self.tree_side_ports(parent, direction)?;
        let (child_index, _) = self.tree_side_ports(child, opposite(direction))?;
        let mut parent_port = *parent_slots.get(parent_index).ok_or(Error::InvalidGraph)?;
        let child_port = *child_slots.get(child_index).ok_or(Error::InvalidGraph)?;
        let child_point = visibility.point(child_port);
        let arrow = self.tree_arrowhead(edge_slot, usize::from(child_is_source));
        if arrows
            .get(&parent_port)
            .is_some_and(|existing| !existing.is_empty() && !existing.contains(arrow))
        {
            let mut best = f64::INFINITY;
            for index in candidates {
                step(&mut work)?;
                if index == parent_index {
                    continue;
                }
                let vertex = *parent_slots.get(index).ok_or(Error::InvalidGraph)?;
                if arrows
                    .get(&vertex)
                    .is_none_or(|existing| existing.contains(arrow))
                {
                    let distance = euclidean_distance(visibility.point(vertex), child_point);
                    if distance < best {
                        parent_port = vertex;
                        best = distance;
                    }
                }
            }
        }

        let parent_point = visibility.point(parent_port);
        let parent_box = self.node_box(parent)?.ok_or(Error::InvalidGraph)?;
        let child_box = self.node_box(child)?.ok_or(Error::InvalidGraph)?;
        let mut child = if let Some(point) =
            aligned_port(parent_box, child_box, direction, parent_point, child_point)
        {
            step(&mut work)?;
            if let Some((work, _)) = work.as_mut() {
                work.reserve(OvgResource::Nodes, 1)?;
            }
            TreePort::Derived(point)
        } else {
            TreePort::Canonical(child_port)
        };
        let requested = child.point(visibility);
        for &slot in child_slots {
            step(&mut work)?;
            if visibility.point(slot) == requested {
                child = TreePort::Canonical(slot);
                break;
            }
        }

        let [parent_midpoint, child_midpoint] =
            tree_midpoints(parent_box, direction, parent_point, requested);
        let parent_port = TreePort::Canonical(parent_port);
        Ok(TreePath {
            child_is_source,
            edge: edge_slot,
            parent,
            parent_orientation: direction,
            source: if child_is_source { child } else { parent_port },
            target: if child_is_source { parent_port } else { child },
            source_midpoint: if child_is_source {
                child_midpoint
            } else {
                parent_midpoint
            },
            target_midpoint: if child_is_source {
                parent_midpoint
            } else {
                child_midpoint
            },
        })
    }

    pub(super) fn source_route_sentinel(
        &self,
        node: usize,
        path: &TreePath,
        visibility: &impl TreeVisibility,
    ) -> Result<Option<SourceTreeRoute>, Error> {
        let edge = &self.ordered_graph.edges[path.edge];
        let Some(line) = route_in_s_shape(path, visibility) else {
            return Ok(None);
        };
        for &vertex in &line {
            let mut owners = visibility.port_owners(vertex).peekable();
            if owners.peek().is_some()
                && !owners.any(|owner| {
                    self.is_descendant_of(edge.from, owner) || self.is_descendant_of(edge.to, owner)
                })
            {
                return Ok(None);
            }
        }

        let source = visibility.center(edge.from).ok_or(Error::InvalidGraph)?;
        let target = visibility.center(edge.to).ok_or(Error::InvalidGraph)?;
        let mut vertices = Vec::with_capacity(line.len() + 2);
        vertices.push(source);
        vertices.extend(line);
        vertices.push(target);
        let side = usize::from(path.child_is_source);
        let parent_annotation = self
            .edge_endpoint_labels
            .get(&path.edge)
            .is_some_and(|headings| headings.size[side].is_some())
            .then_some(path.parent);
        Ok(Some(SourceTreeRoute {
            node,
            edge: path.edge,
            vertices,
            from_port: path.source.point(visibility),
            to_port: path.target.point(visibility),
            parent_annotation,
        }))
    }
}

fn step(
    work: &mut Option<(&mut SourceOvgBuild<'_>, &mut SourceRouteGuard<'_>)>,
) -> Result<(), Error> {
    if let Some((work, stage)) = work.as_mut() {
        work.step(stage)?;
    }
    Ok(())
}

fn aligned_port(
    parent: Box,
    child: Box,
    direction: Direction,
    parent_port: Point,
    child_port: Point,
) -> Option<Point> {
    let within =
        |parent_center: f64, child_center: f64, fixed: f64, initial: f64, start: f64, size: f64| {
            (parent_center - child_center).abs() <= ALIGNMENT_TOLERANCE
                && fixed != initial
                && start + END_OF_NODE_BUFFER < fixed
                && fixed < start + size - END_OF_NODE_BUFFER
        };
    match direction {
        Direction::Top | Direction::Bottom
            if within(
                source_mul_add(parent.width, 0.5, parent.x),
                source_mul_add(child.width, 0.5, child.x),
                parent_port.x,
                child_port.x,
                child.x,
                child.width,
            ) =>
        {
            Some(Point {
                x: parent_port.x,
                y: child_port.y,
            })
        }
        Direction::Left | Direction::Right
            if within(
                source_mul_add(parent.height, 0.5, parent.y),
                source_mul_add(child.height, 0.5, child.y),
                parent_port.y,
                child_port.y,
                child.y,
                child.height,
            ) =>
        {
            Some(Point {
                x: child_port.x,
                y: parent_port.y,
            })
        }
        _ => None,
    }
}

fn tree_midpoints(
    parent: Box,
    direction: Direction,
    parent_port: Point,
    child_port: Point,
) -> [Point; 2] {
    let half = TREE_PARENT_SPACING / 2.;
    let (horizontal, middle) = match direction {
        Direction::Left => (true, parent.x - half),
        Direction::Right => (true, parent.x + parent.width + half),
        Direction::Top => (false, parent.y - half),
        Direction::Bottom => (false, parent.y + parent.height + half),
    };
    [parent_port, child_port].map(|port| {
        if horizontal {
            Point {
                x: middle,
                y: port.y,
            }
        } else {
            Point {
                x: port.x,
                y: middle,
            }
        }
    })
}

fn route_in_s_shape(path: &TreePath, visibility: &impl TreeVisibility) -> Option<Vec<usize>> {
    let mut current = path.source.vertex()?;
    let source = path.source.point(visibility);
    let target = path.target.point(visibility);
    let direction = if path.child_is_source {
        path.parent_orientation
    } else {
        opposite(path.parent_orientation)
    };
    let cross = match direction {
        Direction::Left | Direction::Right if source.y < target.y => Direction::Top,
        Direction::Left | Direction::Right => Direction::Bottom,
        _ if source.x < target.x => Direction::Left,
        _ => Direction::Right,
    };
    let mut line = vec![current];
    for (end, direction) in [
        (path.source_midpoint, direction),
        (path.target_midpoint, cross),
        (target, direction),
    ] {
        while visibility.point(current) != end {
            let point = visibility.point(current);
            let mut nearest = None;
            let mut distance = f64::INFINITY;
            for adjacent in visibility.neighbors(current) {
                let next = visibility.point(adjacent);
                if let Some(candidate) = directional_coordinate(point, next, direction)
                    && candidate < distance
                {
                    nearest = Some(adjacent);
                    distance = candidate;
                }
            }
            current = nearest?;
            line.push(current);
        }
    }
    Some(line)
}

fn directional_coordinate(from: Point, to: Point, direction: Direction) -> Option<f64> {
    match direction {
        Direction::Left if from.y == to.y && from.x < to.x => Some(to.x),
        Direction::Right if from.y == to.y && from.x > to.x => Some(-to.x),
        Direction::Top if from.x == to.x && from.y < to.y => Some(to.y),
        Direction::Bottom if from.x == to.x && from.y > to.y => Some(-to.y),
        _ => None,
    }
}

fn euclidean_distance(first: Point, second: Point) -> f64 {
    let [dx, dy] = [first.x - second.x, first.y - second.y];
    if dx == 0. {
        dy.abs()
    } else if dy == 0. {
        dx.abs()
    } else {
        source_mul_add(dy, dy, dx * dx).sqrt()
    }
}
