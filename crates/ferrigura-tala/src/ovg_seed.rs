// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See d2layouts/d2talalayout/internal/routing/{ovg,ovg_fastpath,ovg_node,ovg_resource}.go,
// internal/nodeshape/{policy,snappoints}.go, and internal/layoutgraph/{geometry_policy,node}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Error, NodeGeometry, Point};

mod boundary;
mod edge_points;
#[doc(hidden)]
pub mod flat_search;
#[doc(hidden)]
pub use flat_search::work::RouteScan;
#[doc(hidden)]
pub mod grid;
mod links;
mod ports;
#[doc(hidden)]
pub mod priority_queue;
mod ranked;
pub(crate) use ports::cylinder_arc_depth;
pub use ports::{
    D2ShapeKind, PortShape, PortSide, PositionedD2Shape, ShapePort, positioned_shape_ports,
    positioned_table_column_port,
};
pub use ranked::{
    RankedVisibility, rectangular_ranked_clustered_linked_visibility,
    rectangular_ranked_compound_linked_visibility, rectangular_ranked_visibility_seed,
};
#[doc(hidden)]
pub mod search;
#[doc(hidden)]
pub mod slingshot;
pub(crate) mod tree_routes;
mod tunnels;

const MIN_PORT_CLEARANCE: f64 = 20.0;
const MIN_ROUTE_NODE_CLEARANCE: f64 = 20.0;
const SLOTS_PER_RECTANGLE: usize = 12;
const SIDE_FRACTIONS: [f64; 3] = [0.25, 0.5, 0.75];

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisibilitySeed {
    pub vertices: Vec<Vertex>,
    pub ports_by_node: Vec<Vec<usize>>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct Vertex {
    pub point: Point,
    pub owners: Vec<PortOwner>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct PortOwner {
    /// Index of the positioned input rectangle.
    pub node: usize,
    /// Bits encode top, left, bottom, and right in that order.
    pub sides: u8,
    pub center: bool,
}

/// Generates port vertices and initial visibility intersections for the
/// visible, unpinned rectangles of one ordinary routing subgraph.
///
/// # Errors
/// Returns an error for invalid rectangle geometry or subgraphs beyond the
/// experimental work limit.
pub fn rectangular_visibility_seed(nodes: &[NodeGeometry]) -> Result<VisibilitySeed, Error> {
    let bounds = rectangle_bounds(nodes)?;
    Ok(visibility_seed(nodes, &bounds, 0, None, None, None))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompoundVisibilityStage {
    Seed,
    EdgePoints,
    BoundaryPoints,
}

/// Builds ports and intersections for a positioned rectangular component with
/// authored container boundaries. Container outlines do not block port rays.
///
/// # Errors
/// Returns an error for malformed ownership or out-of-bounds geometry.
pub fn rectangular_compound_visibility_seed(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    stage: CompoundVisibilityStage,
) -> Result<VisibilitySeed, Error> {
    compound_visibility_seed(
        nodes,
        parents,
        containers,
        edges,
        stage,
        CompoundOvg::default(),
        &[],
    )
}

fn compound_visibility_seed(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    stage: CompoundVisibilityStage,
    options: CompoundOvg<'_>,
    clusters: &[Option<Bounds>],
) -> Result<VisibilitySeed, Error> {
    let with_ports = compound_port_inventory(nodes.len(), parents, containers, edges)?;
    if options.nearby > nodes.len()
        || options
            .ports
            .is_some_and(|ports| ports.len() != nodes.len())
    {
        return Err(Error::InvalidGraph);
    }
    if options
        .shapes
        .is_some_and(|shapes| shapes.len() != nodes.len())
    {
        return Err(Error::InvalidGraph);
    }
    if options.shapes.is_some_and(|shapes| {
        shapes
            .iter()
            .zip(containers)
            .any(|(&shape, &container)| container && shape != PortShape::Square)
    }) {
        return Err(Error::UnsupportedGraph);
    }
    let bounds = rectangle_bounds(nodes)?;
    let mut seed = visibility_seed(
        nodes,
        &bounds,
        options.nearby,
        Some(options.ports.unwrap_or(&with_ports)),
        Some(containers),
        options.shapes,
    );
    if !matches!(stage, CompoundVisibilityStage::Seed) {
        edge_points::add_with_cluster_bounds(
            &mut seed,
            &bounds,
            options.nearby,
            edges,
            Some(containers),
            clusters,
        );
    }
    if matches!(stage, CompoundVisibilityStage::BoundaryPoints) {
        boundary::add_in_scope(
            &mut seed,
            &bounds,
            options.nearby,
            Some(boundary::Frames {
                parents,
                containers,
            }),
            &[],
        );
    }
    Ok(seed)
}

fn compound_port_inventory(
    node_count: usize,
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
) -> Result<Vec<bool>, Error> {
    if edges.len() > super::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if parents.len() != node_count || containers.len() != node_count {
        return Err(Error::InvalidGraph);
    }
    let siblings = |index: usize| parents[index].unwrap_or(node_count);
    let mut connected_scopes = vec![false; node_count + 1];
    for &parent in parents.iter().flatten() {
        if containers.get(parent) != Some(&true) {
            return Err(Error::InvalidGraph);
        }
    }
    for index in 0..parents.len() {
        let mut path = parents[index];
        let mut depth = 0;
        while let Some(parent) = path {
            depth += 1;
            if depth >= parents.len() {
                return Err(Error::InvalidGraph);
            }
            path = parents[parent];
        }
    }
    for &owner in edges.iter().flatten() {
        if owner >= node_count {
            return Err(Error::InvalidGraph);
        }
        connected_scopes[siblings(owner)] = true;
    }
    let with_ports: Vec<_> = (0..node_count)
        .map(|node| connected_scopes[siblings(node)])
        .collect();
    Ok(with_ports)
}

/// Builds direct tunnels between positioned rectangular compound endpoints.
/// # Errors
/// Returns an error for malformed ownership or out-of-bounds geometry.
pub fn rectangular_compound_tunnel_visibility(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
) -> Result<TunnelVisibility, Error> {
    compound_tunnel_visibility(
        nodes,
        parents,
        containers,
        edges,
        incident,
        CompoundOvg::default(),
    )
    .map(|(visibility, _)| visibility)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CompoundOvg<'a> {
    pub shapes: Option<&'a [PortShape]>,
    pub clusters: &'a [flat_search::RoutingCluster],
    pub nearby: usize,
    pub ports: Option<&'a [bool]>,
    pub trees: &'a [tree_routes::Connector],
}

fn compound_tunnel_visibility(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
    options: CompoundOvg<'_>,
) -> Result<(TunnelVisibility, Vec<tree_routes::Path>), Error> {
    if incident.len() != nodes.len()
        || incident.iter().enumerate().any(|(node, slots)| {
            slots
                .iter()
                .any(|&slot| !edges.get(slot).is_some_and(|edge| edge.contains(&node)))
        })
    {
        return Err(Error::InvalidGraph);
    }
    let bounds = rectangle_bounds(nodes)?;
    let grouped = cluster_bounds(&bounds, options.clusters)?;
    let mut seed = compound_visibility_seed(
        nodes,
        parents,
        containers,
        edges,
        CompoundVisibilityStage::EdgePoints,
        options,
        &grouped,
    )?;
    let (plans, ports) = if options.trees.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        tree_routes::add_geometry(&mut seed, nodes, options.trees)?
    };
    let frames = Some(boundary::Frames {
        parents,
        containers,
    });
    boundary::add_in_scope(&mut seed, &bounds, options.nearby, frames, &ports);
    let without_groups = compound_tunnel_incidence(incident, edges, &grouped);
    let base_incidence = without_groups.as_deref().unwrap_or(incident);
    let mut without_trees;
    let final_incidence = if options.trees.is_empty() {
        base_incidence
    } else {
        let mut tree_nodes = vec![false; nodes.len()];
        for tree in options.trees {
            tree_nodes[tree.child] = true;
        }
        without_trees = base_incidence.to_vec();
        for node in &mut without_trees {
            node.retain(|&edge| edges[edge].iter().all(|&owner| !tree_nodes[owner]));
        }
        &without_trees
    };
    Ok((
        tunnels::add_in_scope(
            seed,
            &bounds,
            options.nearby,
            edges,
            frames,
            Some(final_incidence),
            (&ports, options.shapes),
        ),
        plans,
    ))
}

/// Links adjacent visibility points, ports and centers across compound scopes.
/// Centers without a port have no graph vertex and use `usize::MAX` as the slot.
/// # Errors
/// Returns an error for malformed ownership or out-of-bounds geometry.
pub fn rectangular_compound_linked_visibility(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
) -> Result<LinkedVisibility, Error> {
    compound_linked_visibility(nodes, parents, containers, edges, incident, None)
}

pub(crate) fn compound_linked_visibility(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
    shapes: Option<&[PortShape]>,
) -> Result<LinkedVisibility, Error> {
    compound_linked_visibility_with_clusters(
        nodes,
        parents,
        containers,
        edges,
        incident,
        shapes,
        &[],
    )
}

/// Builds ancestor-aware visibility across authored frames and restored leaf clusters.
/// # Errors
/// Rejects malformed ownership, invalid clustered members or out-of-bounds geometry.
pub fn compound_linked_visibility_with_clusters(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
    shapes: Option<&[PortShape]>,
    clusters: &[flat_search::RoutingCluster],
) -> Result<LinkedVisibility, Error> {
    compound_linked_visibility_with_inventory(
        nodes,
        parents,
        containers,
        edges,
        incident,
        CompoundOvg {
            shapes,
            clusters,
            ..CompoundOvg::default()
        },
    )
}

pub(crate) fn compound_linked_visibility_with_inventory(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
    options: CompoundOvg<'_>,
) -> Result<LinkedVisibility, Error> {
    compound_linked_visibility_with_trees(nodes, parents, containers, edges, incident, options)
        .map(|(visibility, _)| visibility)
}

pub(crate) fn compound_linked_visibility_with_trees(
    nodes: &[NodeGeometry],
    parents: &[Option<usize>],
    containers: &[bool],
    edges: &[[usize; 2]],
    incident: &[Vec<usize>],
    options: CompoundOvg<'_>,
) -> Result<(LinkedVisibility, Vec<tree_routes::Path>), Error> {
    let (seed, paths) =
        compound_tunnel_visibility(nodes, parents, containers, edges, incident, options)?;
    let bounds = rectangle_bounds(nodes)?;
    Ok((
        links::connect_in_scope(
            seed,
            &bounds,
            nodes,
            Some(boundary::Frames {
                parents,
                containers,
            }),
        ),
        paths,
    ))
}

fn compound_tunnel_incidence(
    incident: &[Vec<usize>],
    edges: &[[usize; 2]],
    cluster_bounds: &[Option<Bounds>],
) -> Option<Vec<Vec<usize>>> {
    (!cluster_bounds.is_empty()).then(|| {
        incident
            .iter()
            .map(|edges_at_node| {
                edges_at_node
                    .iter()
                    .copied()
                    .filter(|&slot| {
                        edges[slot]
                            .iter()
                            .all(|&owner| cluster_bounds[owner].is_none())
                    })
                    .collect()
            })
            .collect()
    })
}

fn cluster_bounds(
    bounds: &[Bounds],
    clusters: &[flat_search::RoutingCluster],
) -> Result<Vec<Option<Bounds>>, Error> {
    if clusters.is_empty() {
        return Ok(Vec::new());
    }
    let mut grouped = vec![None; bounds.len()];
    for cluster in clusters {
        if cluster.members.len() < 2 {
            return Err(Error::InvalidGraph);
        }
        let first = *bounds.get(cluster.members[0]).ok_or(Error::InvalidGraph)?;
        let hull = cluster.members.iter().try_fold(first, |hull, &member| {
            let member = bounds.get(member).ok_or(Error::InvalidGraph)?;
            Ok::<_, Error>(Bounds {
                left: hull.left.min(member.left),
                right: hull.right.max(member.right),
                top: hull.top.min(member.top),
                bottom: hull.bottom.max(member.bottom),
            })
        })?;
        for &member in &cluster.members {
            if grouped[member].replace(hull).is_some() {
                return Err(Error::InvalidGraph);
            }
        }
    }
    Ok(grouped)
}

fn rectangle_bounds(nodes: &[NodeGeometry]) -> Result<Vec<Bounds>, Error> {
    if nodes.len() > super::MAX_NODES {
        return Err(Error::WorkLimit);
    }
    nodes.iter().map(Bounds::try_from).collect()
}

fn visibility_seed(
    nodes: &[NodeGeometry],
    bounds: &[Bounds],
    nearby: usize,
    with_ports: Option<&[bool]>,
    containers: Option<&[bool]>,
    shapes: Option<&[PortShape]>,
) -> VisibilitySeed {
    let order = (0..nodes.len()).filter(|&node| with_ports.is_none_or(|active| active[node]));
    let mut seed = ports_in_order(nodes, order, shapes);
    add_intersections(&mut seed.vertices, bounds, nearby, containers);
    seed
}

fn ports_in_order(
    nodes: &[NodeGeometry],
    order: impl Iterator<Item = usize>,
    shapes: Option<&[PortShape]>,
) -> VisibilitySeed {
    let mut seed = VisibilitySeed {
        vertices: Vec::with_capacity(SLOTS_PER_RECTANGLE * nodes.len()),
        ports_by_node: vec![Vec::new(); nodes.len()],
    };
    let mut occupied = HashMap::with_capacity(SLOTS_PER_RECTANGLE * nodes.len());
    for index in order {
        let node = &nodes[index];
        let shape = shapes.map_or(PortShape::Square, |shapes| shapes[index]);
        let mut ports = Vec::with_capacity(shape.port_count());
        for snap in positioned_shape_ports(shape, node) {
            let port = *occupied.entry(point_key(snap.point)).or_insert_with(|| {
                let index = seed.vertices.len();
                seed.vertices.push(Vertex {
                    point: snap.point,
                    owners: Vec::new(),
                });
                index
            });
            let owners = &mut seed.vertices[port].owners;
            let side = snap.side.flag();
            if let Some(owner) = owners.last_mut().filter(|owner| owner.node == index) {
                owner.sides |= side;
                owner.center |= snap.center;
            } else {
                owners.push(PortOwner {
                    node: index,
                    sides: side,
                    center: snap.center,
                });
            }
            ports.push(port);
        }
        seed.ports_by_node[index] = ports;
    }
    seed
}

/// Adds the reference's perimeter and halfway vertices after the initial
/// port intersections for an ordinary rectangular routing subgraph.
///
/// Each edge is a pair of positioned node indices in reference routing order.
///
/// # Errors
/// Returns an error for invalid geometry or endpoints and for a subgraph
/// beyond the supported replay work limit.
pub fn rectangular_edge_visibility_seed(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
) -> Result<VisibilitySeed, Error> {
    if edges.len() > super::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if edges.iter().flatten().any(|&index| index >= nodes.len()) {
        return Err(Error::InvalidGraph);
    }
    let mut seed = rectangular_visibility_seed(nodes)?;
    let bounds: Vec<_> = nodes
        .iter()
        .map(Bounds::try_from)
        .collect::<Result<_, _>>()?;
    edge_points::add(&mut seed, &bounds, 0, edges, None);
    Ok(seed)
}

/// Adds routing layer, port-ray and corner vertices outside the graph bounds
/// after the reference's edge perimeter and halfway vertices.
///
/// # Errors
/// Returns an error for invalid geometry or endpoints and for a subgraph
/// beyond the supported replay work limit.
pub fn rectangular_boundary_visibility_seed(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
) -> Result<VisibilitySeed, Error> {
    let mut seed = rectangular_edge_visibility_seed(nodes, edges)?;
    let bounds: Vec<_> = nodes
        .iter()
        .map(Bounds::try_from)
        .collect::<Result<_, _>>()?;
    boundary::add(&mut seed, &bounds, 0, &[]);
    Ok(seed)
}

/// The ordinary visibility graph immediately after tunnel endpoints and links
/// have been added, before the general adjacent-vertex connection pass.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelVisibility {
    pub vertices: Vec<Vertex>,
    pub ports_by_node: Vec<Vec<usize>>,
    pub tunnel_links: Vec<[usize; 2]>,
}

/// Builds the reference's ordered tunnel links and port-slot additions for
/// an already positioned ordinary rectangular routing subgraph.
///
/// # Errors
/// Returns an error for invalid geometry or endpoints and for a subgraph
/// beyond the supported replay work limit.
pub fn rectangular_tunnel_visibility(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
) -> Result<TunnelVisibility, Error> {
    let seed = rectangular_boundary_visibility_seed(nodes, edges)?;
    let bounds: Vec<_> = nodes
        .iter()
        .map(Bounds::try_from)
        .collect::<Result<_, _>>()?;
    Ok(tunnels::add(seed, &bounds, 0, edges, &[]))
}

/// Fully linked flat rectangular OVG. Tunnel links occupy the ordered prefix
/// of `links`. Center and port slots retain the distinct vertex identities of
/// the reference even when coordinates coincide.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedVisibility {
    pub vertices: Vec<Vertex>,
    pub ports_by_node: Vec<Vec<usize>>,
    pub centers_by_node: Vec<usize>,
    pub links: Vec<[usize; 2]>,
    pub tunnel_link_count: usize,
    pub near_port_owners: Vec<Vec<usize>>,
}

impl LinkedVisibility {
    /// Adds the frozen port and bend points to the position lookup used by
    /// standalone routing. Caller-owned geometry is kept outside the OVG.
    pub(crate) fn retain_positioned_paths<'a>(
        &mut self,
        routes: impl IntoIterator<Item = ([usize; 2], &'a [Point])>,
        work: &mut usize,
    ) -> Result<Vec<Vec<usize>>, Error> {
        let mut slots = self
            .vertices
            .iter()
            .enumerate()
            .map(|(index, vertex)| (point_key(vertex.point), index))
            .collect::<std::collections::HashMap<_, _>>();
        let ordered_pair = |a: usize, b: usize| [a.min(b), a.max(b)];
        let mut links = self
            .links
            .iter()
            .map(|&[a, b]| ordered_pair(a, b))
            .collect::<HashSet<_>>();
        let mut retained = Vec::new();
        for ([from, to], points) in routes {
            grid::charge(work, points.len().saturating_add(2))?;
            let source = self.centers_by_node[from];
            let target = self.centers_by_node[to];
            let mut vertices = vec![source];
            for &point in points {
                let index = *slots.entry(point_key(point)).or_insert_with(|| {
                    let index = self.vertices.len();
                    self.vertices.push(Vertex {
                        point,
                        owners: Vec::new(),
                    });
                    self.near_port_owners.push(Vec::new());
                    index
                });
                vertices.push(index);
            }
            vertices.push(target);
            vertices.dedup();
            for pair in vertices.windows(2) {
                if links.insert(ordered_pair(pair[0], pair[1])) {
                    self.links.push([pair[0], pair[1]]);
                }
            }
            retained.push(vertices);
        }
        Ok(retained)
    }
}

/// Builds the connected visibility graph used to route ordinary positioned
/// rectangles, including tunnels, obstacle-aware links, and port proximity.
///
/// # Errors
/// Returns an error for invalid geometry or endpoints and for a subgraph
/// beyond the supported replay work limit.
pub fn rectangular_linked_visibility(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
) -> Result<LinkedVisibility, Error> {
    rectangular_linked_visibility_with_nearby(nodes, edges, 0)
}

/// Builds a component's linked OVG with nearby rectangles from other components
/// at the start of `nodes`. The edge owners are indices in the complete list
/// and always refer to the active component after that prefix.
/// # Errors
/// Returns invalid graph for bad node or edge geometry, or work limit for
/// excessive node and edge counts.
pub fn rectangular_linked_visibility_with_nearby(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
    nearby: usize,
) -> Result<LinkedVisibility, Error> {
    rectangular_tree_visibility(nodes, edges, nearby, &[]).map(|(visibility, _)| visibility)
}

/// Builds positioned visibility links using the routing port policy of each
/// node. Shape policies follow `nodes`, including the nearby prefix.
/// # Errors
/// Returns invalid graph for mismatched shape policies, invalid geometry or
/// endpoints, or work limit for excessive node and edge counts.
pub fn linked_visibility_with_port_shapes(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
    nearby: usize,
    shapes: &[PortShape],
) -> Result<LinkedVisibility, Error> {
    if shapes.len() != nodes.len() {
        return Err(Error::InvalidGraph);
    }
    // The pinned Go adapter charges table columns against its input node limit.
    let column_count: usize = shapes
        .iter()
        .map(|shape| usize::from(shape.table_columns()))
        .sum();
    if nodes.len().saturating_add(column_count) > 10_000 {
        return Err(Error::WorkLimit);
    }
    grouped_visibility(nodes, edges, nearby, &[], &[], Some(shapes))
        .map(|(visibility, _)| visibility)
}

pub(crate) fn rectangular_tree_visibility(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
    nearby: usize,
    trees: &[tree_routes::Connector],
) -> Result<(LinkedVisibility, Vec<tree_routes::Path>), Error> {
    rectangular_grouped_visibility(nodes, edges, nearby, trees, &[])
}

pub(crate) fn rectangular_grouped_visibility(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
    nearby: usize,
    trees: &[tree_routes::Connector],
    clusters: &[Vec<usize>],
) -> Result<(LinkedVisibility, Vec<tree_routes::Path>), Error> {
    grouped_visibility(nodes, edges, nearby, trees, clusters, None)
}

fn grouped_visibility(
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
    nearby: usize,
    trees: &[tree_routes::Connector],
    clusters: &[Vec<usize>],
    shapes: Option<&[PortShape]>,
) -> Result<(LinkedVisibility, Vec<tree_routes::Path>), Error> {
    if edges.len() > super::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if nearby > nodes.len()
        || edges
            .iter()
            .flatten()
            .any(|&owner| !(nearby..nodes.len()).contains(&owner))
    {
        return Err(Error::InvalidGraph);
    }
    let bounds = rectangle_bounds(nodes)?;
    let mut seed = visibility_seed(nodes, &bounds, nearby, None, None, shapes);
    edge_points::add(&mut seed, &bounds, nearby, edges, None);
    let (tree_plans, extra_ports) = if trees.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        tree_routes::add_geometry(&mut seed, nodes, trees)?
    };
    boundary::add(&mut seed, &bounds, nearby, &extra_ports);
    let filtered_edges = if trees.is_empty() && clusters.is_empty() {
        None
    } else {
        let mut special = vec![false; nodes.len()];
        for child in trees
            .iter()
            .map(|tree| tree.child)
            .chain(clusters.iter().flatten().copied())
        {
            *special.get_mut(child).ok_or(Error::InvalidGraph)? = true;
        }
        Some(
            edges
                .iter()
                .copied()
                .filter(|&[from, to]| !special[from] && !special[to])
                .collect::<Vec<_>>(),
        )
    };
    let tunnel_edges = filtered_edges.as_deref().unwrap_or(edges);
    let graph = tunnels::add_with_shapes(seed, &bounds, nearby, tunnel_edges, &extra_ports, shapes);
    Ok((links::connect(graph, &bounds, nodes), tree_plans))
}

fn append_unowned(vertices: &mut Vec<Vertex>, occupied: &mut HashSet<(u64, u64)>, point: Point) {
    if occupied.insert(point_key(point)) {
        vertices.push(Vertex {
            point,
            owners: Vec::new(),
        });
    }
}

fn point_key(point: Point) -> (u64, u64) {
    (key(point.x), key(point.y))
}

fn key(coordinate: f64) -> u64 {
    if coordinate == 0.0 {
        0
    } else {
        coordinate.to_bits()
    }
}

#[derive(Default)]
struct PortLines {
    columns: HashMap<u64, Vec<usize>>,
    rows: HashMap<u64, Vec<usize>>,
}

impl PortLines {
    fn new(vertices: &[Vertex]) -> Self {
        let mut lines = Self::default();
        for (index, vertex) in vertices
            .iter()
            .enumerate()
            .filter(|(_, vertex)| !vertex.owners.is_empty())
        {
            let (x, y) = point_key(vertex.point);
            lines.columns.entry(x).or_default().push(index);
            lines.rows.entry(y).or_default().push(index);
        }
        lines
    }

    fn visible(
        &self,
        vertices: &[Vertex],
        bounds: &[Bounds],
        nearby: usize,
        point: Point,
        required: usize,
        containers: Option<&[bool]>,
    ) -> bool {
        let (x, y) = point_key(point);
        let column = self.columns.get(&x).map_or(&[][..], Vec::as_slice);
        let row = self.rows.get(&y).map_or(&[][..], Vec::as_slice);
        sees_owners(
            vertices,
            [column, row],
            bounds,
            nearby,
            point,
            required,
            containers,
        )
    }
}

fn add_intersections(
    vertices: &mut Vec<Vertex>,
    bounds: &[Bounds],
    nearby: usize,
    containers: Option<&[bool]>,
) {
    let lines = PortLines::new(vertices);
    // The reference enumerates the Cartesian product in sorted X/Y order.
    let mut xs: Vec<_> = lines.columns.keys().copied().map(f64::from_bits).collect();
    let mut ys: Vec<_> = lines.rows.keys().copied().map(f64::from_bits).collect();
    xs.sort_unstable_by(f64::total_cmp);
    ys.sort_unstable_by(f64::total_cmp);
    for x in xs {
        let column = &lines.columns[&key(x)];
        for &y in &ys {
            let row = &lines.rows[&key(y)];
            let point = Point { x, y };
            if too_close_to_port(vertices, column, y, |p| p.y)
                || too_close_to_port(vertices, row, x, |p| p.x)
                || bounds.iter().enumerate().skip(nearby).any(|(index, node)| {
                    containers.is_none_or(|groups| !groups[index]) && node.near(point)
                })
                || !sees_owners(
                    vertices,
                    [column, row],
                    bounds,
                    nearby,
                    point,
                    2,
                    containers,
                )
            {
                continue;
            }
            vertices.push(Vertex {
                point,
                owners: Vec::new(),
            });
        }
    }
}

fn too_close_to_port(
    vertices: &[Vertex],
    line: &[usize],
    coordinate: f64,
    axis: impl Fn(Point) -> f64,
) -> bool {
    line.iter().any(|&index| {
        let nearby = axis(vertices[index].point);
        (coordinate - MIN_PORT_CLEARANCE..=coordinate + MIN_PORT_CLEARANCE).contains(&nearby)
    })
}

fn sees_owners(
    vertices: &[Vertex],
    [column, row]: [&[usize]; 2],
    bounds: &[Bounds],
    nearby: usize,
    point: Point,
    required: usize,
    containers: Option<&[bool]>,
) -> bool {
    if column.is_empty() && row.is_empty() {
        // Without any aligned port the reference accepts the candidate.
        return true;
    }
    let mut visible_owner = None;
    for &index in column.iter().chain(row) {
        let port = &vertices[index];
        for owner in &port.owners {
            if visible_owner == Some(owner.node) {
                continue;
            }
            let body = &bounds[owner.node];
            if port.point.x == point.x && (point.x == body.left || point.x == body.right)
                || port.point.y == point.y && (point.y == body.top || point.y == body.bottom)
            {
                continue;
            }
            if bounds.iter().enumerate().skip(nearby).any(|(index, node)| {
                index != owner.node
                    && containers.is_none_or(|groups| !groups[index])
                    && node.blocks_axis_segment(port.point, point)
            }) {
                continue;
            }
            // Initial intersections need two owners, edge fill points one.
            if required == 1 || visible_owner.is_some() {
                return true;
            }
            visible_owner = Some(owner.node);
        }
    }
    false
}

#[derive(Clone, Copy)]
struct Bounds {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl TryFrom<&NodeGeometry> for Bounds {
    type Error = Error;

    fn try_from(node: &NodeGeometry) -> Result<Self, Self::Error> {
        let right = node.x + node.width;
        let bottom = node.y + node.height;
        if !node.x.is_finite()
            || !node.y.is_finite()
            || !right.is_finite()
            || !bottom.is_finite()
            || right <= node.x
            || bottom <= node.y
        {
            return Err(Error::InvalidGraph);
        }
        Ok(Self {
            left: node.x,
            right,
            top: node.y,
            bottom,
        })
    }
}

impl Bounds {
    fn near(&self, point: Point) -> bool {
        self.left - MIN_ROUTE_NODE_CLEARANCE <= point.x
            && point.x <= self.right + MIN_ROUTE_NODE_CLEARANCE
            && self.top - MIN_ROUTE_NODE_CLEARANCE <= point.y
            && point.y <= self.bottom + MIN_ROUTE_NODE_CLEARANCE
    }

    fn blocks_axis_segment(&self, start: Point, end: Point) -> bool {
        // On an axis-aligned segment, closed bounding-box intersection is
        // equivalent to the reference's endpoint checks and clipping test.
        self.left <= start.x.max(end.x)
            && start.x.min(end.x) <= self.right
            && self.top <= start.y.max(end.y)
            && start.y.min(end.y) <= self.bottom
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        nodes: Vec<NodeGeometry>,
        expected: VisibilitySeed,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct EdgePointsCase {
        edges: Vec<[usize; 2]>,
        added_points: Vec<[f64; 2]>,
    }

    fn observatory() -> (Vec<NodeGeometry>, Vec<[usize; 2]>, VisibilitySeed) {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("ovg_seed/vertices.json")).unwrap();
        let case = cases
            .into_iter()
            .find(|case| case.name == "Observatory services measured graph at initial OVG routing")
            .unwrap();
        let fixture: EdgePointsCase =
            serde_json::from_str(include_str!("ovg_seed/edge-points.json")).unwrap();
        let mut expected = case.expected;
        expected
            .vertices
            .extend(fixture.added_points.into_iter().map(|[x, y]| Vertex {
                point: Point { x, y },
                owners: Vec::new(),
            }));
        (case.nodes, fixture.edges, expected)
    }

    #[test]
    fn matches_pinned_go_observatory_edge_fill_points() {
        let (nodes, edges, expected) = observatory();
        let actual = rectangular_edge_visibility_seed(&nodes, &edges).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn matches_pinned_go_observatory_boundary_points() {
        let (nodes, edges, expected) = observatory();
        let actual = rectangular_boundary_visibility_seed(&nodes, &edges).unwrap();
        let (prefix, boundary) = actual.vertices.split_at(expected.vertices.len());
        assert_eq!(prefix, expected.vertices);
        assert_eq!(actual.ports_by_node, expected.ports_by_node);
        // Go ranges over the port owner map in this stage, so the suffix
        // has no defined vertex order. The exact coordinates are stable.
        let points: HashSet<_> = boundary
            .iter()
            .map(|vertex| point_key(vertex.point))
            .collect();
        let fixture: Vec<[f64; 2]> =
            serde_json::from_str(include_str!("ovg_seed/boundary-points.json")).unwrap();
        let expected: HashSet<_> = fixture
            .into_iter()
            .map(|[x, y]| point_key(Point { x, y }))
            .collect();
        assert!(boundary.iter().all(|vertex| vertex.owners.is_empty()));
        assert_eq!(boundary.len(), points.len());
        assert_eq!(points, expected);
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct TunnelCase {
        vertices: Vec<Vertex>,
        added_ports: Vec<Vec<usize>>,
        links: Vec<[usize; 2]>,
    }

    #[test]
    fn matches_pinned_go_observatory_tunnel_links_and_ports() {
        let (nodes, edges, _) = observatory();
        let before = rectangular_boundary_visibility_seed(&nodes, &edges).unwrap();
        let actual = rectangular_tunnel_visibility(&nodes, &edges).unwrap();
        let fixture: TunnelCase =
            serde_json::from_str(include_str!("ovg_seed/tunnels.json")).unwrap();
        let expected_ports: Vec<_> = before
            .ports_by_node
            .iter()
            .zip(fixture.added_ports)
            .map(|(base, added)| base.iter().copied().chain(added).collect::<Vec<_>>())
            .collect();
        let (prefix, added) = actual.vertices.split_at(before.vertices.len());
        assert_eq!(prefix, before.vertices);
        assert_eq!(added, fixture.vertices);
        assert_eq!(actual.ports_by_node, expected_ports);
        assert_eq!(actual.tunnel_links, fixture.links);
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LinksCase {
        vertex_count: usize,
        tunnel_link_count: usize,
        links: Vec<[usize; 2]>,
        near_ports: Vec<[usize; 2]>,
    }

    #[test]
    fn matches_pinned_go_observatory_visibility_links_and_near_ports() {
        let (nodes, edges, _) = observatory();
        let graph = rectangular_linked_visibility(&nodes, &edges).unwrap();
        let fixture: LinksCase = serde_json::from_str(include_str!("ovg_seed/links.json")).unwrap();
        assert_eq!(graph.vertices.len(), fixture.vertex_count);
        assert_eq!(graph.tunnel_link_count, fixture.tunnel_link_count);
        let mut centers = vec![None; graph.vertices.len()];
        for (owner, &vertex) in graph.centers_by_node.iter().enumerate() {
            centers[vertex] = Some(owner);
        }
        // Only vertex storage order is unspecified at the Go boundary.
        // Canonical identities preserve link and adjacency ordering.
        let mut ordered: Vec<_> = (0..graph.vertices.len()).collect();
        ordered.sort_unstable_by(|&a, &b| {
            let first = graph.vertices[a].point;
            let second = graph.vertices[b].point;
            first
                .x
                .total_cmp(&second.x)
                .then_with(|| first.y.total_cmp(&second.y))
                .then_with(|| centers[a].cmp(&centers[b]))
        });
        let mut remap = vec![0; graph.vertices.len()];
        for (index, &original) in ordered.iter().enumerate() {
            remap[original] = index;
        }
        let links: Vec<_> = graph
            .links
            .iter()
            .map(|link| link.map(|vertex| remap[vertex]))
            .collect();
        assert_eq!(links, fixture.links);
        let marks: Vec<_> = ordered
            .iter()
            .enumerate()
            .flat_map(|(canonical, &original)| {
                graph.near_port_owners[original]
                    .iter()
                    .map(move |&owner| [canonical, owner])
            })
            .collect();
        assert_eq!(marks, fixture.near_ports);
    }

    #[test]
    fn matches_pinned_go_ports_and_initial_intersections() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("ovg_seed/vertices.json")).unwrap();
        for case in cases {
            let actual = rectangular_visibility_seed(&case.nodes).unwrap();
            assert_eq!(actual, case.expected, "{}", case.name);
        }
    }
}

#[cfg(test)]
#[path = "ovg_seed/upstream_tests.rs"]
mod upstream_tests;

#[cfg(test)]
#[path = "ovg_seed/shaped_tests.rs"]
mod shaped_tests;
