// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{combine,combine_snapshot}.go.

use std::collections::{HashMap, HashSet};

use super::{GraphArena, ViewId, combine_guard, step};
use crate::layout_graph::{MAX_EDGES, MAX_NODES};
use crate::limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS, WorkError, WorkGuard};
use crate::{Error, Point};

pub(super) struct CombineJournal<'a> {
    pub(super) arena: &'a mut GraphArena,
    pub(super) combined: ViewId,
    pub(super) has_nears: bool,
    pub(super) complete: bool,
    nodes: Vec<Position>,
    routes: HashMap<usize, Vec<Point>>,
}

struct Position {
    node: usize,
    owner: Option<ViewId>,
    top_left: Option<Point>,
}

impl<'a> CombineJournal<'a> {
    pub(super) fn capture(
        arena: &'a mut GraphArena,
        master: ViewId,
        graphs: &[ViewId],
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        snapshot_work: &mut Option<i64>,
    ) -> Result<Self, Error> {
        let mut nodes = Vec::new();
        let mut seen_nodes = HashSet::new();
        let mut seen_edges = HashSet::new();
        let mut routes = HashMap::new();
        let mut point_capacity = 0;
        let mut has_nears = false;
        for view in std::iter::once(master).chain(graphs.iter().copied()) {
            let graph = arena.view(view);
            for &node in &graph.nodes {
                step(work)?;
                if seen_nodes.insert(node) {
                    if seen_nodes.len() > MAX_NODES {
                        return Err(Error::WorkLimit);
                    }
                    nodes.push(node);
                    has_nears |= !arena.node_state[node].nears.is_empty();
                }
            }
            for &edge in &graph.edges {
                step(work)?;
                if seen_edges.insert(edge) {
                    if seen_edges.len() > MAX_EDGES {
                        return Err(Error::WorkLimit);
                    }
                    if let Some(route) = arena.edge_routes.get(&edge) {
                        point_capacity += route.capacity();
                        if point_capacity > MAX_POSITIONED_ROUTE_POINTS {
                            return Err(Error::WorkLimit);
                        }
                        for _ in route {
                            step(work)?;
                        }
                        routes.insert(edge, route.clone());
                    }
                }
            }
        }
        let mut position_guard = combine_guard(cancellation)?;
        let nodes = capture_positions(arena, nodes, &mut position_guard);
        *snapshot_work = Some(position_guard.used());
        let nodes = nodes?;
        let combined = ViewId(arena.views.len());
        arena.views.push(arena.empty_view_with_entities(master));
        Ok(Self {
            arena,
            combined,
            has_nears,
            complete: false,
            nodes,
            routes,
        })
    }
}

impl Drop for CombineJournal<'_> {
    fn drop(&mut self) {
        if self.complete {
            return;
        }
        for entry in &self.nodes {
            let state = &mut self.arena.node_state[entry.node];
            state.top_left = entry.top_left;
            state.graph = entry.owner;
        }
        for (&edge, points) in &self.routes {
            self.arena
                .edge_routes
                .get_mut(&edge)
                .expect("captured route")
                .copy_from_slice(points);
        }
        self.arena.views.truncate(self.combined.0);
    }
}

fn capture_positions(
    arena: &GraphArena,
    seeds: Vec<usize>,
    work: &mut WorkGuard<'_>,
) -> Result<Vec<Position>, Error> {
    let mut positions = Vec::with_capacity(seeds.len());
    let mut seen = HashSet::new();
    let mut queue = Vec::with_capacity(seeds.len());
    let mut enqueue = |node, view, queue: &mut Vec<_>| {
        if seen.insert(node) {
            if seen.len() > MAX_NODES {
                return Err(Error::WorkLimit);
            }
            step(work)?;
            let state = &arena.node_state[node];
            positions.push(Position {
                node,
                owner: state.graph,
                top_left: state.top_left,
            });
            queue.push((node, view));
        }
        Ok(())
    };
    for node in seeds {
        enqueue(node, arena.node_state[node].graph, &mut queue)?;
    }
    let mut index = 0;
    while let Some(&(node, graph)) = queue.get(index) {
        index += 1;
        let Some(view) = graph else { continue };
        let state = &arena.node_state[node];
        if state.is_container
            && let Some(children) = arena.containers(view).get(&Some(node))
        {
            for &child in children {
                enqueue(child, graph, &mut queue)?;
            }
        }
        if state.is_cluster_vessel
            && let Some(cluster) = arena.clusters(view).get(&node)
        {
            for &child in &arena.cluster_records[cluster.0].nodes {
                enqueue(child, graph, &mut queue)?;
            }
        }
        if let Some(sequence) = arena.sequences(view).get(&node) {
            for &child in &arena.sequence_records[sequence.0].nodes {
                enqueue(child, graph, &mut queue)?;
            }
        }
    }
    work.finish().map_err(WorkError::into_layout_error)?;
    Ok(positions)
}
