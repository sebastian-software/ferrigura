// SPDX-License-Identifier: MPL-2.0
// Ported from pinned D2 TALA: internal/placement/{dejitter,tuning}.go.

use super::compaction::Axis;
use super::measured::MeasuredComponent;
use super::refinement::{Compound, cell_size, exact_overlap};
use super::sized_cost::{Bounds, EdgeCost};
use super::transition::{Spacing, edge_gaps, loop_reservations, overlaps_at};
use super::{MAX_OPTIMIZATION_WORK, Work, order_ranks};
use crate::layout_graph::{
    Component, CompoundRoutingOrder, LayoutGraph, tree_preprocess::TreePreprocess,
};
use crate::{Error, Graph, NodeGeometry, Point, valid_dimension};

const JITTER_THRESHOLD: f64 = 80.0;
const SIGN_FLIP_PADDING: f64 = 5.0;

#[derive(Clone, Copy)]
struct Endpoint {
    edge: usize,
    reverse: bool,
}

impl Endpoint {
    fn index(self, length: usize, offset: usize) -> usize {
        if self.reverse {
            length - 1 - offset
        } else {
            offset
        }
    }

    fn point(self, path: &[Point], offset: usize) -> Point {
        path[self.index(path.len(), offset)]
    }

    fn nearest(self, path: &[Point]) -> [Point; 2] {
        [self.point(path, 0), self.point(path, 1)]
    }
}

/// Runs the node adjustment between the first and second routing passes.
/// Geometry is committed together if the complete stage succeeds.
///
/// # Errors
/// Rejects mismatched body or path ownership, or exhausted placement work.
pub fn dejitter(
    graph: &Graph,
    owners: &[[usize; 2]],
    node_order: &[usize],
    nodes: &mut [NodeGeometry],
    paths: &mut [Vec<Point>],
) -> Result<bool, Error> {
    dejitter_with_topology(
        graph,
        owners,
        node_order,
        nodes,
        paths,
        DejitterTopology::default(),
    )
}

#[derive(Default)]
pub(crate) struct DejitterTopology<'a> {
    pub cluster_nodes: &'a [bool],
    pub tree_nodes: &'a [bool],
    pub incident_order: Option<&'a [Vec<usize>]>,
    pub separate_loop_corners: bool,
}

/// Adjusts ordinary compound rectangles and their incident paths after the
/// first routing pass. Returns whether the engine must route a second time.
///
/// Nodes use canonical D2 depth-first order. Paths use authored graph edge
/// order and run from each canonical source (after source-only arrow reversal).
///
/// # Errors
/// Returns an error for unsupported positioned compound topology, mismatched
/// body or path ownership, or exhausted adjustment work.
pub fn dejitter_compound_routes(
    graph: &Graph,
    nodes: &mut [NodeGeometry],
    paths: &mut [Vec<Point>],
) -> Result<bool, Error> {
    dejitter_compound_routes_with_clusters(graph, nodes, paths, &[])
}

/// Adjusts the restored compound route pass while retaining cluster geometry.
/// Cluster flags use the same canonical D2 order as the positioned bodies.
/// # Errors
/// Rejects malformed cluster or route ownership and exhausted work.
pub fn dejitter_compound_routes_with_clusters(
    graph: &Graph,
    nodes: &mut [NodeGeometry],
    paths: &mut [Vec<Point>],
    cluster_nodes: &[bool],
) -> Result<bool, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let routing_order = CompoundRoutingOrder::new(&translated)?;
    dejitter_compound_routes_in_order(
        graph,
        &translated,
        &routing_order,
        nodes,
        paths,
        DejitterTopology {
            cluster_nodes,
            ..DejitterTopology::default()
        },
    )
}

pub(crate) fn dejitter_compound_routes_in_order(
    graph: &Graph,
    translated: &LayoutGraph,
    routing_order: &CompoundRoutingOrder,
    nodes: &mut [NodeGeometry],
    paths: &mut [Vec<Point>],
    topology: DejitterTopology<'_>,
) -> Result<bool, Error> {
    let mut restored = TreePreprocess::from_authored(translated);
    restored.containers.clone_from(&routing_order.children);
    if nodes.len() != translated.nodes.len()
        || nodes
            .iter()
            .zip(&translated.nodes)
            .any(|(body, node)| graph.nodes[node.input_index].id != body.id)
    {
        return Err(Error::InvalidGraph);
    }
    let indices: Vec<_> = (0..nodes.len()).collect();
    let measured = MeasuredComponent::project_scope(
        graph,
        translated,
        &Component {
            nodes: indices.clone(),
            edges: (0..translated.edges.len()).collect(),
        },
        &indices,
        translated.direction,
    );
    let mut scorer = EdgeCost::new(&measured.graph, nodes, cell_size(nodes), &indices)?;
    let parents: Vec<_> = translated.nodes.iter().map(|node| node.parent).collect();
    scorer.set_positioned_compound(&measured.node_ids, &parents, &indices, Vec::new())?;
    let compound = Compound::new(translated, &restored, Vec::new(), Vec::new());
    adjust_routes(
        &measured.graph,
        &measured.edge_owners,
        &routing_order.nodes,
        nodes,
        paths,
        RouteAdjustment {
            scorer: &scorer,
            compound: Some((&compound, &routing_order.incident)),
            topology,
        },
    )
}

pub(crate) fn dejitter_with_topology(
    graph: &Graph,
    owners: &[[usize; 2]],
    node_order: &[usize],
    nodes: &mut [NodeGeometry],
    paths: &mut [Vec<Point>],
    topology: DejitterTopology<'_>,
) -> Result<bool, Error> {
    let scorer = EdgeCost::new(graph, nodes, cell_size(nodes), node_order)?;
    adjust_routes(
        graph,
        owners,
        node_order,
        nodes,
        paths,
        RouteAdjustment {
            scorer: &scorer,
            compound: None,
            topology,
        },
    )
}

struct RouteAdjustment<'a> {
    scorer: &'a EdgeCost,
    compound: Option<(&'a Compound<'a>, &'a [Vec<usize>])>,
    topology: DejitterTopology<'a>,
}

fn adjust_routes(
    graph: &Graph,
    owners: &[[usize; 2]],
    node_order: &[usize],
    nodes: &mut [NodeGeometry],
    paths: &mut [Vec<Point>],
    adjustment: RouteAdjustment<'_>,
) -> Result<bool, Error> {
    let RouteAdjustment {
        scorer,
        compound: routed_compound,
        topology,
    } = adjustment;
    order_ranks(nodes.len(), node_order)?;
    if nodes.len() != graph.nodes.len()
        || owners.len() != paths.len()
        || paths.len() != graph.edges.len()
        || nodes.iter().any(|node| {
            !node.x.is_finite()
                || !node.y.is_finite()
                || !valid_dimension(node.width)
                || !valid_dimension(node.height)
        })
        || paths.iter().any(|path| {
            path.len() < 2
                || path
                    .iter()
                    .any(|point| !point.x.is_finite() || !point.y.is_finite())
        })
        || [topology.cluster_nodes, topology.tree_nodes]
            .iter()
            .any(|members| !members.is_empty() && members.len() != nodes.len())
        || topology
            .incident_order
            .is_some_and(|incident| incident.len() != nodes.len())
    {
        return Err(Error::InvalidGraph);
    }
    let mut adjacent = vec![Vec::new(); nodes.len()];
    for (edge, &[first, last]) in owners.iter().enumerate() {
        if first >= nodes.len() || last >= nodes.len() {
            return Err(Error::InvalidGraph);
        }
        adjacent[first].push(Endpoint {
            edge,
            reverse: false,
        });
        // A self-loop is one incident edge. D2 prefers its source port
        // when both endpoints share this node.
        if first != last {
            adjacent[last].push(Endpoint {
                edge,
                reverse: true,
            });
        }
    }
    if let Some((_, ordered_incidence)) = routed_compound {
        for (node, incident) in ordered_incidence.iter().enumerate() {
            adjacent[node] = incident
                .iter()
                .map(|&edge| Endpoint {
                    edge,
                    reverse: owners[edge][0] != node,
                })
                .collect();
        }
    } else if let Some(order) = topology.incident_order {
        for (edges, original) in adjacent.iter_mut().zip(order) {
            if edges.len() != original.len() {
                return Err(Error::InvalidGraph);
            }
            let mut ranked = Vec::with_capacity(edges.len());
            for &slot in original {
                let endpoint = edges
                    .iter()
                    .position(|endpoint| endpoint.edge == slot)
                    .ok_or(Error::InvalidGraph)?;
                ranked.push(edges.swap_remove(endpoint));
            }
            *edges = ranked;
        }
    }
    let compound = routed_compound.map(|(compound, _)| compound);
    let mut workspace = Workspace {
        nodes: nodes.to_vec(),
        paths: paths.to_vec(),
        owners,
        original: nodes,
        gaps: edge_gaps(
            graph,
            &loop_reservations(graph, nodes, topology.separate_loop_corners),
        )?,
        work: Work::new(MAX_OPTIMIZATION_WORK),
        compound,
    };
    let mut changed = false;
    for &node in node_order {
        if topology.cluster_nodes.get(node) == Some(&true)
            || topology.tree_nodes.get(node) == Some(&true)
            || compound.is_some_and(|compound| compound.is_frame(node))
        {
            continue;
        }
        let previous = scorer.symmetry(node, &workspace.nodes, &mut workspace.work)?;
        let endpoints = &adjacent[node];
        for &endpoint in endpoints {
            let other = owners[endpoint.edge][usize::from(!endpoint.reverse)];
            if topology.cluster_nodes.get(other) == Some(&true) {
                continue;
            }
            let path = &workspace.paths[endpoint.edge];
            let Some((axis, amount)) = jitter(endpoint, path) else {
                continue;
            };
            if let Some(updates) = workspace.propose(node, endpoint, endpoints, axis, amount)?
                && workspace.move_node(node, axis, amount, previous, scorer)?
            {
                workspace.apply(endpoint, updates);
                changed = true;
            }
        }
    }
    if changed {
        let Workspace {
            nodes: adjusted_nodes,
            paths: adjusted_paths,
            ..
        } = workspace;
        nodes.clone_from_slice(&adjusted_nodes);
        paths.clone_from_slice(&adjusted_paths);
    }
    Ok(changed)
}

struct Workspace<'a> {
    nodes: Vec<NodeGeometry>,
    paths: Vec<Vec<Point>>,
    owners: &'a [[usize; 2]],
    original: &'a [NodeGeometry],
    gaps: Vec<Vec<Spacing>>,
    work: Work,
    compound: Option<&'a Compound<'a>>,
}

struct Update {
    endpoint: Endpoint,
    port: Point,
    bend: Point,
}

impl Workspace<'_> {
    fn propose(
        &mut self,
        node: usize,
        current: Endpoint,
        adjacent: &[Endpoint],
        axis: Axis,
        delta: f64,
    ) -> Result<Option<Vec<Update>>, Error> {
        let padded_delta = if delta < 0.0 {
            delta - SIGN_FLIP_PADDING
        } else {
            delta + SIGN_FLIP_PADDING
        };
        let mut updates = Vec::with_capacity(adjacent.len());
        for &endpoint in adjacent {
            self.work.add(1)?;
            let path = &self.paths[endpoint.edge];
            let [port, bend] = endpoint.nearest(path);
            let tangent = coordinate(axis, port) == coordinate(axis, bend);
            let diagonal = path.len() == 2 && port.x != bend.x && port.y != bend.y;
            let shifted_port = shifted(axis, port, delta);
            if diagonal {
                updates.push(Update {
                    endpoint,
                    port: shifted_port,
                    bend,
                });
                continue;
            }
            if tangent && path.len() == 2 {
                return Ok(None);
            }
            let shifted_bend = if tangent {
                shifted(axis, bend, delta)
            } else {
                bend
            };
            let before = if tangent { bend } else { port };
            let pivot = if tangent {
                endpoint.point(path, 2)
            } else {
                bend
            };
            if (!tangent || endpoint.edge != current.edge)
                && flips(
                    coordinate(axis, before),
                    coordinate(axis, pivot),
                    padded_delta,
                )
            {
                return Ok(None);
            }
            let owners = self.owners[endpoint.edge];
            for (index, obstacle) in self.nodes.iter().enumerate() {
                self.work.add(1)?;
                if index != node
                    && !owners.contains(&index)
                    && !self.compound.is_some_and(|compound| {
                        owners
                            .iter()
                            .any(|&owner| compound.descends_from(owner, index))
                    })
                    && Bounds::from(obstacle).blocks(shifted_port, shifted_bend)
                {
                    return Ok(None);
                }
            }
            updates.push(Update {
                endpoint,
                port: shifted_port,
                bend: shifted_bend,
            });
        }
        Ok(Some(updates))
    }

    fn move_node(
        &mut self,
        node: usize,
        axis: Axis,
        delta: f64,
        previous: f64,
        scorer: &EdgeCost,
    ) -> Result<bool, Error> {
        let original = self.nodes[node].clone();
        let mut trial = original.clone();
        match axis {
            Axis::Horizontal => trial.x += delta,
            Axis::Vertical => trial.y += delta,
        }
        if self.compound.is_none() && !self.admits_body(node, &trial)? {
            return Ok(false);
        }
        let old = Bounds::from(&original);
        let moved = Bounds::from(&trial);
        let mut prior_hits = 0;
        let mut trial_hits = 0;
        for (owners, path) in self.owners.iter().zip(&self.paths) {
            self.work.add(path.len())?;
            if owners.contains(&node) {
                continue;
            }
            for segment in path.windows(2) {
                prior_hits += usize::from(old.blocks(segment[0], segment[1]));
                trial_hits += usize::from(moved.blocks(segment[0], segment[1]));
            }
        }
        if trial_hits > prior_hits {
            return Ok(false);
        }
        if self
            .compound
            .and_then(|compound| compound.parent(node))
            .is_some_and(|parent| {
                let frame = &self.nodes[parent];
                let mut inside = 0;
                for x in [trial.x, trial.x + trial.width] {
                    for y in [trial.y, trial.y + trial.height] {
                        inside += usize::from(
                            x >= frame.x
                                && x <= frame.x + frame.width
                                && y >= frame.y
                                && y <= frame.y + frame.height,
                        );
                    }
                }
                inside > 0 && inside < 4
            })
        {
            return Ok(false);
        }
        self.nodes[node] = trial;
        if scorer.symmetry(node, &self.nodes, &mut self.work)? < previous {
            self.nodes[node] = original;
            return Ok(false);
        }
        if let Some(compound) = self.compound {
            let mut previous = self.nodes.clone();
            previous[node] = original;
            compound.apply(&mut self.nodes);
            for index in 0..self.nodes.len() {
                let adjusted = &self.nodes[index];
                if adjusted != &previous[index] {
                    let adjusted = adjusted.clone();
                    if !self.admits_body(index, &adjusted)? {
                        self.nodes = previous;
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }

    fn admits_body(&mut self, node: usize, trial: &NodeGeometry) -> Result<bool, Error> {
        for (index, other) in self.nodes.iter().enumerate() {
            self.work.add(1)?;
            if index == node
                || self
                    .compound
                    .is_some_and(|compound| compound.is_enclosing_pair(node, index))
            {
                continue;
            }
            let spacing = self.gaps[node][index];
            let before = &self.original[node];
            let before_peer = &self.original[index];
            let overlaps = |body: &NodeGeometry, peer: &NodeGeometry| {
                overlaps_at(
                    body,
                    peer,
                    Point {
                        x: body.x,
                        y: body.y,
                    },
                    spacing,
                )
            };
            // All accepted moves share the transaction's initial overlap
            // exceptions, even as its rollback points advance.
            if overlaps(trial, other) && !overlaps(before, before_peer)
                || exact_overlap(trial, other) && !exact_overlap(before, before_peer)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn apply(&mut self, current: Endpoint, updates: Vec<Update>) {
        for Update {
            endpoint,
            port,
            bend,
        } in updates
        {
            let path = &mut self.paths[endpoint.edge];
            let first = endpoint.index(path.len(), 0);
            let second = endpoint.index(path.len(), 1);
            path[first] = port;
            path[second] = bend;
        }
        let path = &mut self.paths[current.edge];
        let first_bend = current.index(path.len(), if current.reverse { 2 } else { 1 });
        path.drain(first_bend..first_bend + 2);
    }
}

fn jitter(endpoint: Endpoint, path: &[Point]) -> Option<(Axis, f64)> {
    if path.len() < 4 {
        return None;
    }
    let [port, first, second, ahead] = [0, 1, 2, 3].map(|i| endpoint.point(path, i));
    let dx = second.x - first.x;
    let dy = second.y - first.y;
    if (dx * dx + dy * dy).sqrt() > JITTER_THRESHOLD {
        return None;
    }
    let axis = if first.y == second.y {
        Axis::Horizontal
    } else {
        Axis::Vertical
    };
    let across = axis.opposite();
    let (start, end, lane) = (
        coordinate(across, port),
        coordinate(across, ahead),
        coordinate(across, first),
    );
    if (start > lane && end > lane) || (start < lane && end < lane) {
        return None;
    }
    let delta = coordinate(axis, second) - coordinate(axis, first);
    (delta != 0.0).then(|| (axis, delta.round()))
}

fn coordinate(axis: Axis, point: Point) -> f64 {
    match axis {
        Axis::Horizontal => point.x,
        Axis::Vertical => point.y,
    }
}

fn shifted(axis: Axis, mut point: Point, delta: f64) -> Point {
    match axis {
        Axis::Horizontal => point.x += delta,
        Axis::Vertical => point.y += delta,
    }
    point
}

fn flips(before: f64, pivot: f64, delta: f64) -> bool {
    (before < pivot && before + delta > pivot) || (before > pivot && before + delta < pivot)
}

#[cfg(test)]
mod tests;
