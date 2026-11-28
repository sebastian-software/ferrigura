// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,ovg,tree_routes,tuning}.go.

use std::collections::HashMap;

use serde::Serialize;

use super::{
    IndexError, IndexWork, LinkedVisibility, PortOwner, Vertex, VisibilitySeed, point_key,
};
use crate::layout_graph::Direction;
use crate::{Error, NodeGeometry, Point};

const TREE_PARENT_SPACING: f64 = 100.0;
const ALIGNMENT_TOLERANCE: f64 = 10.0;
const END_BUFFER: f64 = 5.0;

/// Positioned parent-child geography and authored edge orientation. Tree
/// edges enter the visibility builder in positioned graph-node order.
#[derive(Clone, Copy)]
pub(crate) struct Connector {
    pub edge: usize,
    pub parent: usize,
    pub child: usize,
    pub orientation: Direction,
    pub from_child: bool,
    pub parent_arrow: bool,
    pub fixed: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Path {
    pub edge: usize,
    pub source_port: Point,
    pub source_midpoint: Point,
    pub target_midpoint: Point,
    pub target_port: Point,
    pub fixed: bool,
}

pub(super) fn add_geometry(
    seed: &mut VisibilitySeed,
    bodies: &[NodeGeometry],
    connectors: &[Connector],
    work: &mut IndexWork<'_>,
) -> Result<(Vec<Path>, Vec<Vec<usize>>), Error> {
    let mut index: HashMap<_, _> = seed
        .vertices
        .iter()
        .enumerate()
        .map(|(slot, vertex)| (point_key(vertex.point), slot))
        .collect();
    let mut path_plans = Vec::with_capacity(connectors.len());
    let mut parent_arrows = vec![0_u8; seed.vertices.len()];
    let mut extra_ports = vec![Vec::new(); bodies.len()];
    for &connector in connectors {
        work.step().map_err(IndexError::layout_error)?;
        let [parent, child] = [connector.parent, connector.child].map(|slot| bodies.get(slot));
        let parent = parent.ok_or(Error::InvalidGraph)?;
        let child = child.ok_or(Error::InvalidGraph)?;
        if connector.parent == connector.child {
            return Err(Error::InvalidGraph);
        }
        let side = side_index(connector.orientation);
        let child_side = (side + 2) % 4;
        let parent_ports = &seed.ports_by_node[connector.parent][side * 3..(side + 1) * 3];
        let child_port = seed.ports_by_node[connector.child][child_side * 3 + 1];
        let child_point = seed.vertices[child_port].point;
        let parent_port = head_compatible_port(
            parent_ports,
            child_point,
            connector.parent_arrow,
            &seed.vertices,
            &parent_arrows,
        );
        let parent_point = seed.vertices[parent_port].point;
        let child_point = aligned_port(
            parent,
            child,
            connector.orientation,
            parent_point,
            child_point,
        );
        let [parent_mid, child_mid] =
            midpoints(parent, connector.orientation, parent_point, child_point);
        let [source_port, source_midpoint, target_midpoint, target_port] = if connector.from_child {
            [child_point, child_mid, parent_mid, parent_point]
        } else {
            [parent_point, parent_mid, child_mid, child_point]
        };
        for point in [source_midpoint, target_midpoint] {
            add_point(&mut seed.vertices, &mut index, point, work)
                .map_err(IndexError::layout_error)?;
        }
        let child_port = add_point(&mut seed.vertices, &mut index, child_point, work)
            .map_err(IndexError::layout_error)?;
        let owners = &mut seed.vertices[child_port].owners;
        if let Err(slot) = owners.binary_search_by_key(&connector.child, |owner| owner.node) {
            owners.insert(
                slot,
                PortOwner {
                    node: connector.child,
                    sides: 1 << child_side,
                    center: false,
                },
            );
            extra_ports[connector.child].push(child_port);
        }
        // Only canonical center/side slots can be selected as parent ports.
        parent_arrows[parent_port] |= arrow_bit(connector.parent_arrow);
        path_plans.push(Path {
            edge: connector.edge,
            source_port,
            source_midpoint,
            target_midpoint,
            target_port,
            fixed: connector.fixed,
        });
    }
    Ok((path_plans, extra_ports))
}

fn add_point(
    vertices: &mut Vec<Vertex>,
    index: &mut HashMap<(u64, u64), usize>,
    point: Point,
    work: &mut IndexWork<'_>,
) -> Result<usize, IndexError> {
    work.step()?;
    Ok(match index.entry(point_key(point)) {
        std::collections::hash_map::Entry::Occupied(slot) => *slot.get(),
        std::collections::hash_map::Entry::Vacant(slot) => {
            work.reserve_node()?;
            let next = vertices.len();
            vertices.push(Vertex {
                point,
                owners: Vec::new(),
            });
            slot.insert(next);
            next
        }
    })
}

fn arrow_bit(arrow: bool) -> u8 {
    1 << u8::from(arrow)
}

fn head_compatible_port(
    ports: &[usize],
    child: Point,
    arrow: bool,
    vertices: &[Vertex],
    parent_arrows: &[u8],
) -> usize {
    let center = ports[1];
    let fits =
        |slot: usize| parent_arrows[slot] == 0 || parent_arrows[slot] & arrow_bit(arrow) != 0;
    if fits(center) {
        return center;
    }
    ports
        .iter()
        .copied()
        .enumerate()
        .filter(|&(index, slot)| index != 1 && fits(slot))
        .map(|(_, slot)| {
            let candidate = vertices[slot].point;
            let [dx, dy] = [candidate.x - child.x, candidate.y - child.y];
            (slot, (dx * dx + dy * dy).sqrt())
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map_or(center, |(slot, _)| slot)
}

fn side_index(direction: Direction) -> usize {
    match direction {
        Direction::Top => 0,
        Direction::Left => 1,
        Direction::Bottom => 2,
        Direction::Right => 3,
    }
}

fn aligned_port(
    parent: &NodeGeometry,
    child: &NodeGeometry,
    orientation: Direction,
    parent_port: Point,
    child_port: Point,
) -> Point {
    let may_adjust = |parent_center: f64, child_center: f64, side: f64, start: f64, width: f64| {
        (parent_center - child_center).abs() <= ALIGNMENT_TOLERANCE
            && start + END_BUFFER < side
            && side < start + width - END_BUFFER
    };
    match orientation {
        Direction::Top | Direction::Bottom
            if may_adjust(
                parent.x + parent.width / 2.0,
                child.x + child.width / 2.0,
                parent_port.x,
                child.x,
                child.width,
            ) =>
        {
            Point {
                x: parent_port.x,
                y: child_port.y,
            }
        }
        Direction::Left | Direction::Right
            if may_adjust(
                parent.y + parent.height / 2.0,
                child.y + child.height / 2.0,
                parent_port.y,
                child.y,
                child.height,
            ) =>
        {
            Point {
                x: child_port.x,
                y: parent_port.y,
            }
        }
        _ => child_port,
    }
}

fn midpoints(
    parent: &NodeGeometry,
    orientation: Direction,
    parent_port: Point,
    child_port: Point,
) -> [Point; 2] {
    let half = TREE_PARENT_SPACING / 2.0;
    let (axis, side) = match orientation {
        Direction::Left => (true, parent.x - half),
        Direction::Right => (true, parent.x + parent.width + half),
        Direction::Top => (false, parent.y - half),
        Direction::Bottom => (false, parent.y + parent.height + half),
    };
    [parent_port, child_port].map(|port| {
        if axis {
            Point { x: side, y: port.y }
        } else {
            Point { x: port.x, y: side }
        }
    })
}

/// Follows the nearest visible axis-adjacent vertex along each leg of the
/// source route. An obstructed or foreign-port path goes to ordinary search.
pub(crate) fn trace_fixed(
    graph: &LinkedVisibility,
    plans: &[Path],
    owners: &[[usize; 2]],
) -> Vec<(usize, Vec<usize>)> {
    let ports: HashMap<_, _> = graph
        .vertices
        .iter()
        .enumerate()
        .filter(|(_, vertex)| !vertex.owners.is_empty())
        .map(|(index, vertex)| (point_key(vertex.point), index))
        .collect();
    let mut adjacent = vec![Vec::new(); graph.vertices.len()];
    for &[a, b] in &graph.links {
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    plans
        .iter()
        .filter(|plan| plan.fixed)
        .filter_map(|plan| {
            let &owners = owners.get(plan.edge)?;
            let &source = ports.get(&point_key(plan.source_port))?;
            let mut visited = vec![source];
            for goal in [plan.source_midpoint, plan.target_midpoint, plan.target_port] {
                walk_leg(graph, &adjacent, &mut visited, goal)?;
            }
            for &index in &visited {
                let ports = &graph.vertices[index].owners;
                if !ports.is_empty() && !ports.iter().any(|port| owners.contains(&port.node)) {
                    return None;
                }
            }
            visited.insert(0, graph.centers_by_node[owners[0]]);
            visited.push(graph.centers_by_node[owners[1]]);
            Some((plan.edge, visited))
        })
        .collect()
}

fn walk_leg(
    graph: &LinkedVisibility,
    adjacent: &[Vec<usize>],
    visited: &mut Vec<usize>,
    goal: Point,
) -> Option<()> {
    let mut current = *visited.last()?;
    while graph.vertices[current].point != goal {
        let point = graph.vertices[current].point;
        let horizontal = point.y == goal.y;
        let position = |p: Point| if horizontal { p.x } else { p.y };
        let progress = |p| {
            let wanted = position(goal) - position(point);
            let delta = position(p) - position(point);
            delta != 0.0
                && delta.is_sign_positive() == wanted.is_sign_positive()
                && delta.abs() <= wanted.abs()
        };
        let on_axis = |p: Point| {
            if horizontal {
                point.y == p.y
            } else {
                point.x == p.x
            }
        };
        let distance = |p| (position(p) - position(point)).abs();
        current = adjacent[current]
            .iter()
            .copied()
            .map(|slot| (slot, graph.vertices[slot].point))
            .filter(|&(_, p)| on_axis(p) && progress(p))
            .min_by(|&(_, a), &(_, b)| distance(a).total_cmp(&distance(b)))?
            .0;
        visited.push(current);
    }
    Some(())
}

#[cfg(test)]
mod tests;
