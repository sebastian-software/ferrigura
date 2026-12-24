// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,route,route_search_guard}.go.

use super::{GraphArena, ViewId, go_grow_route_points};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::go_sort;
use crate::ovg_seed::{RouteScan, slingshot::Orientation};
use crate::{Error, Point};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SourceRoute {
    pub(crate) edge: usize,
    /// Full visibility path, including the two centers.
    pub(crate) points: Vec<Point>,
    /// The winning router's endpoint ports, used to compare parallel routes.
    pub(crate) ports: [Point; 2],
}

#[derive(Debug, PartialEq)]
pub(crate) struct SourceRouteUpdate {
    pub(crate) edge: usize,
    pub(crate) points: Vec<Point>,
}

pub(crate) trait SelectedRouteWork: RouteScan {
    fn bind(&mut self) -> Result<(), Error>;
    fn finish(&mut self) -> Result<(), Error>;
}

pub(crate) fn prepare_selected_routes(
    arena: &GraphArena,
    view: ViewId,
    routes: &mut [SourceRoute],
    selected: Option<&FastHashSet<usize>>,
    work: &mut impl SelectedRouteWork,
    reorder_parallel: bool,
) -> Result<Vec<SourceRouteUpdate>, Error> {
    prepare_route_entries(arena, view, routes, selected, work, reorder_parallel)
}

// The router owns every route value. Optional entries let the same preparer
// check a nullable source route in its differential and invariant tests.
trait RouteEntry {
    fn route(&self) -> Option<&SourceRoute>;
    fn route_mut(&mut self) -> &mut SourceRoute;
}

impl RouteEntry for SourceRoute {
    fn route(&self) -> Option<&SourceRoute> {
        Some(self)
    }

    fn route_mut(&mut self) -> &mut SourceRoute {
        self
    }
}

fn prepare_route_entries(
    arena: &GraphArena,
    view: ViewId,
    routes: &mut [impl RouteEntry],
    selected: Option<&FastHashSet<usize>>,
    work: &mut impl SelectedRouteWork,
    reorder_parallel: bool,
) -> Result<Vec<SourceRouteUpdate>, Error> {
    work.bind()?;
    let result = prepare_updates(arena, view, routes, selected, work, reorder_parallel).and_then(
        |updates| {
            work.finish()?;
            Ok(updates)
        },
    );
    if result.is_err() {
        work.finish()?;
    }
    result
}

fn prepare_updates(
    arena: &GraphArena,
    view: ViewId,
    routes: &mut [impl RouteEntry],
    selected: Option<&FastHashSet<usize>>,
    work: &mut impl RouteScan,
    reorder_parallel: bool,
) -> Result<Vec<SourceRouteUpdate>, Error> {
    let mut positions = None;
    if let Some(selected) = selected {
        let mut selected_positions = Vec::with_capacity(selected.len());
        let mut found = FastHashSet::with_capacity_and_hasher(selected.len(), FastBuildHasher);
        for (position, entry) in routes.iter().enumerate() {
            work.step()?;
            let edge = entry.route().ok_or(Error::InvalidGraph)?.edge;
            if !selected.contains(&edge) {
                continue;
            }
            if !found.insert(edge) {
                return Err(Error::InvalidGraph);
            }
            selected_positions.push(position);
        }
        if found.len() != selected.len() {
            return Err(Error::InvalidGraph);
        }
        positions = Some(selected_positions);
    }

    let count = positions.as_ref().map_or(routes.len(), Vec::len);
    let indices =
        || (0..count).map(|position| positions.as_ref().map_or(position, |row| row[position]));
    for index in indices() {
        work.step()?;
        let route = routes[index].route().ok_or(Error::InvalidGraph)?;
        let edge = arena
            .ordered_graph
            .edges
            .get(route.edge)
            .ok_or(Error::InvalidGraph)?;
        let node_count = arena.ordered_graph.nodes.len();
        if edge.from >= node_count || edge.to >= node_count || route.points.len() < 2 {
            return Err(Error::InvalidGraph);
        }
        work.steps(route.points.len())?;
    }

    if reorder_parallel {
        reorder_selected_routes(arena, view, routes, indices(), work)?;
    }

    work.add(count)?;
    let mut updates = Vec::with_capacity(count);
    for index in indices() {
        work.step()?;
        let route = routes[index].route().expect("validated selected route");
        work.add(route.points.len())?;
        updates.push(SourceRouteUpdate {
            edge: route.edge,
            points: segment_endpoints(&route.points),
        });
    }
    Ok(updates)
}

pub(crate) fn apply_route_updates(arena: &mut GraphArena, updates: Vec<SourceRouteUpdate>) {
    for update in updates {
        arena.edge_routes.insert(update.edge, update.points);
    }
}

pub(super) fn segment_endpoints(path: &[Point]) -> Vec<Point> {
    let mut result = Vec::new();
    let mut push = |point| {
        if result.len() == result.capacity() {
            let capacity = go_grow_route_points(result.capacity(), result.len() + 1);
            result.reserve_exact(capacity - result.len());
        }
        result.push(point);
    };

    push(path[1]);
    for triple in path[1..path.len().saturating_sub(1)].windows(3) {
        let [last, current, next] = [triple[0], triple[1], triple[2]];
        if (current.x == last.x && current.x != next.x)
            || (current.y == last.y && current.y != next.y)
        {
            push(current);
        }
    }
    push(path[path.len() - 2]);
    result
}

fn reorder_selected_routes(
    arena: &GraphArena,
    view: ViewId,
    routes: &mut [impl RouteEntry],
    indices: impl ExactSizeIterator<Item = usize> + Clone,
    work: &mut impl RouteScan,
) -> Result<(), Error> {
    work.add(indices.len())?;
    let mut buckets = Vec::new();
    let mut grouped = FastHashSet::with_capacity_and_hasher(indices.len(), FastBuildHasher);
    for (offset, index) in indices.clone().enumerate() {
        work.step()?;
        if !grouped.insert(index) {
            continue;
        }
        let mut bucket = vec![index];
        for other in indices.clone().skip(offset + 1) {
            work.step()?;
            if grouped.contains(&other) {
                continue;
            }
            if can_swap_edges(arena, routes, [index, other], indices.clone(), work)? {
                bucket.push(other);
                grouped.insert(other);
            }
        }
        if bucket.len() > 1 {
            buckets.push(bucket);
        }
    }

    let active = &arena.view(view).edges;
    work.add(active.len())?;
    let mut edge_indices = FastHashMap::with_capacity_and_hasher(active.len(), FastBuildHasher);
    for (index, &edge) in active.iter().enumerate() {
        work.step()?;
        edge_indices.insert(edge, index);
    }

    for mut bucket in buckets {
        work.step()?;
        reserve_sort(bucket.len(), work)?;
        go_sort::sort(&mut bucket, |a, b| {
            let first = routes[a].route().expect("validated selected route");
            let second = routes[b].route().expect("validated selected route");
            let first_edge = &arena.ordered_graph.edges[first.edge];
            let second_edge = &arena.ordered_graph.edges[second.edge];
            let aligned_port = second.ports[usize::from(first_edge.from != second_edge.from)];
            if is_vertical(orientation(arena, first_edge.from, first_edge.to)) {
                first.ports[0].x < aligned_port.x
            } else {
                first.ports[0].y < aligned_port.y
            }
        });

        work.add(bucket.len())?;
        let mut edges = Vec::with_capacity(bucket.len());
        for &route in &bucket {
            work.step()?;
            edges.push(
                routes[route]
                    .route()
                    .expect("validated selected route")
                    .edge,
            );
        }
        reserve_sort(edges.len(), work)?;
        go_sort::sort(&mut edges, |a, b| {
            edge_indices.get(&a) < edge_indices.get(&b)
        });
        for (index, edge) in bucket.into_iter().zip(edges) {
            work.step()?;
            let route = routes[index].route_mut();
            if arena.ordered_graph.edges[route.edge].from != arena.ordered_graph.edges[edge].from {
                work.add(route.points.len())?;
                route.ports.swap(0, 1);
                route.points.reverse();
            }
            route.edge = edge;
        }
    }
    work.check()
}

fn can_swap_edges(
    arena: &GraphArena,
    routes: &[impl RouteEntry],
    [a, b]: [usize; 2],
    all: impl Iterator<Item = usize>,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    let first = routes[a].route().expect("validated selected route");
    let second = routes[b].route().expect("validated selected route");
    let [first_edge, second_edge] =
        [first, second].map(|route| &arena.ordered_graph.edges[route.edge]);
    let from = first_edge.from;
    let to = first_edge.to;
    let same_direction = from == second_edge.from && to == second_edge.to;
    if [first, second].iter().any(|route| {
        arena
            .edge_columns
            .get(&route.edge)
            .is_some_and(|ends| ends.iter().any(Option::is_some))
    }) || from == to
        || second_edge.from == second_edge.to
        || !(same_direction || from == second_edge.to && to == second_edge.from)
    {
        return Ok(false);
    }

    let alignment = orientation(arena, from, to);
    if alignment.diagonal().is_some() {
        return Ok(false);
    }
    if same_direction {
        let different_sides = match alignment {
            Orientation::Top | Orientation::Bottom => {
                first.ports[0].y != second.ports[0].y || first.ports[1].y != second.ports[1].y
            }
            Orientation::Left | Orientation::Right => {
                first.ports[0].x != second.ports[0].x || first.ports[1].x != second.ports[1].x
            }
            _ => false,
        };
        if different_sides {
            return Ok(false);
        }
    }

    for index in all {
        work.step()?;
        if index == a || index == b {
            continue;
        }
        let ports = routes[index]
            .route()
            .expect("validated selected route")
            .ports;
        if first
            .ports
            .into_iter()
            .chain(second.ports)
            .any(|port| ports.contains(&port))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn orientation(arena: &GraphArena, from: usize, to: usize) -> Orientation {
    match (arena.node_box(from), arena.node_box(to)) {
        (Ok(Some(source)), Ok(Some(target))) => Orientation::between_boxes(source, target),
        _ => Orientation::Overlap,
    }
}

fn is_vertical(orientation: Orientation) -> bool {
    matches!(orientation, Orientation::Top | Orientation::Bottom)
}

fn reserve_sort(length: usize, work: &mut impl RouteScan) -> Result<(), Error> {
    if length < 2 {
        return work.step();
    }
    let levels = (usize::BITS - (length - 1).leading_zeros()) as usize;
    let Some(units) = length.checked_mul(levels) else {
        work.check()?;
        return Err(Error::WorkLimit);
    };
    work.add(units)
}

#[cfg(test)]
mod tests;
