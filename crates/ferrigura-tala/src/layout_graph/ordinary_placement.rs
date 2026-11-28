// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go and
// internal/layoutgraph/{graph,node}.go.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::cluster_workspace::{Capture, ClusterWorkspace};
use super::leaf_clusters::Endpoint;
use super::ordinary_trees::{TreeAttachment, place_ordinary_trees};
use super::{Direction, LayoutGraph, OrientationTrial, Shape};
use crate::go_rand::GoRand;
use crate::ovg_seed::flat_search::{
    Appearance, BranchTopology, FixedPath, FlatSearch, MaterializedRoute, OrdinaryEdge,
    RoutingCluster, Weights, fix_cluster_edge_branching,
};
use crate::ovg_seed::{LinkedVisibility, rectangular_grouped_visibility, tree_routes};
use crate::route_output::Anchor;
use crate::sizeless::{
    ClusterLink, ClusterMember, ClusterRefinement, PlacementOrder, RefinementSnapshot,
    RefinementStage, RefinementTopology, SizedCandidates, SizedStep, combine_flat_components,
    direct_flat_component_for_trial, first_sized_candidates_with_clusters,
    optimize_sized_with_cluster_candidates, refine_component, sized_phase_snapshots_with_clusters,
};
use crate::{Edge, EdgeGeometry, Error, Graph, Layout, Node, NodeGeometry, Point};

mod candidate;
mod dejitter;

pub(crate) use candidate::ClusteredFlat;
pub(crate) use dejitter::dejitter_initial_routes;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementCapture {
    before_trees: Capture,
    after_trees: Capture,
    node_placement: Capture,
    attachments: Vec<AttachmentCapture>,
    refinement: Vec<RefinementSnapshot>,
    cleanup: Capture,
    routing_ready: Capture,
}

#[derive(Serialize)]
struct AttachmentCapture {
    node: String,
    edge: String,
    orientation: Direction,
    hint: Option<Anchor>,
    percentage: f64,
}

/// Captures ordinary flat, measured leaves and detached trees through placement.
///
/// # Errors
/// Rejects invalid measurements, unsupported preprocessing, or placement work limits.
pub fn checkpoint(input: &Graph, seed: i64) -> Result<PlacementCapture, Error> {
    let mut graph = LayoutGraph::translate(input)?;
    graph.prescale();
    let mut local = Vec::new();
    let mut placed = place(&graph, seed, |workspace| {
        local.push(workspace.capture(&graph))
    })?;
    let [before_trees, after_trees] = local.try_into().map_err(|_| Error::InvalidGraph)?;
    let node_placement = placed.workspace.capture(&graph);
    let mut refinement = Vec::new();
    let mut cleanup = None;
    prepare_routing(
        &graph,
        &mut placed,
        |stage, nodes| {
            refinement.push(RefinementSnapshot {
                stage,
                nodes: nodes.to_vec(),
            });
        },
        |workspace| cleanup = Some(workspace.capture(&graph)),
    )?;
    Ok(PlacementCapture {
        before_trees,
        after_trees,
        node_placement,
        attachments: placed
            .attachments
            .iter()
            .map(|attached| AttachmentCapture {
                node: graph.nodes[attached.node].id.to_string(),
                edge: graph.edges[attached.edge].id.to_string(),
                orientation: attached.orientation,
                hint: attached.hint,
                percentage: attached.percentage,
            })
            .collect(),
        refinement,
        cleanup: cleanup.ok_or(Error::InvalidGraph)?,
        routing_ready: placed.workspace.capture(&graph),
    })
}

/// Refines one packed scope, restores original endpoints, then pads active bodies.
pub(crate) fn prepare_routing(
    graph: &LayoutGraph,
    placed: &mut Placement,
    observe: impl FnMut(RefinementStage, &[NodeGeometry]),
    before_pad: impl FnOnce(&ClusterWorkspace),
) -> Result<(), Error> {
    let projection = Projection::new(graph, &placed.workspace)?;
    let before = positions(&placed.workspace)?;
    let attached: HashSet<_> = placed
        .attachments
        .iter()
        .map(|attached| Endpoint::Node(attached.node))
        .collect();
    let tree_members: Vec<_> = placed
        .workspace
        .nodes
        .iter()
        .map(|node| attached.contains(node))
        .collect();
    let cluster_vessels: Vec<_> = placed
        .workspace
        .nodes
        .iter()
        .map(|node| matches!(node, Endpoint::Vessel(_)))
        .collect();
    let cluster_links = cluster_links(&placed.workspace)?;
    let incidence = refinement_incidence(&placed.workspace)?;
    let mut cluster_refinements = cluster_refinements(&placed.workspace)?;
    let bodies = refine_component(
        &projection.graph,
        &before,
        projection.order(),
        RefinementTopology {
            tree_members: Some(&tree_members),
            tree_sentinels: Some(&placed.tree_sentinels),
            cluster_vessels: Some(&cluster_vessels),
            clusters: &cluster_links,
            incidence: Some(&incidence),
            cluster_refinements: &mut cluster_refinements,
            orientation: None,
        },
        observe,
    )?;
    apply_positions(&mut placed.workspace, &bodies)?;
    apply_cluster_refinements(&mut placed.workspace, cluster_refinements)?;
    placed.workspace.expand()?;
    before_pad(&placed.workspace);
    for node in placed.workspace.nodes.clone() {
        let position = placed
            .workspace
            .node_mut(node)
            .position
            .as_mut()
            .ok_or(Error::InvalidGraph)?;
        position.x += 1_000.0;
        position.y += 1_000.0;
    }
    Ok(())
}

pub(super) fn apply_cluster_refinements(
    workspace: &mut ClusterWorkspace,
    refinements: impl IntoIterator<Item = ClusterRefinement>,
) -> Result<(), Error> {
    for refinement in refinements {
        let Endpoint::Vessel(index) = workspace.nodes[refinement.vessel] else {
            return Err(Error::InvalidGraph);
        };
        let cluster = &mut workspace.clusters[index];
        cluster.desired_arrangement = refinement.desired;
        cluster.arrangement = refinement.arrangement;
        cluster.padding = refinement.padding;
        let origin = cluster.vessel.position.ok_or(Error::InvalidGraph)?;
        for (&member, geometry) in cluster.members.iter().zip(refinement.members) {
            workspace.authored[member].position = Some(Point {
                x: origin.x + geometry.offset.x,
                y: origin.y + geometry.offset.y,
            });
        }
    }
    Ok(())
}

pub(super) fn cluster_refinements(
    workspace: &ClusterWorkspace,
) -> Result<Vec<ClusterRefinement>, Error> {
    let slots: HashMap<_, _> = workspace
        .nodes
        .iter()
        .enumerate()
        .map(|(i, &node)| (node, i))
        .collect();
    let mut refinements = Vec::new();
    for index in workspace.cluster_rdfs_order() {
        let endpoint = Endpoint::Vessel(index);
        let cluster = &workspace.clusters[index];
        let origin = cluster.vessel.position.ok_or(Error::InvalidGraph)?;
        let members = cluster
            .members
            .iter()
            .map(|&index| {
                let node = &workspace.authored[index];
                let position = node.position.ok_or(Error::InvalidGraph)?;
                Ok(ClusterMember {
                    id: node.id,
                    offset: Point {
                        x: position.x - origin.x,
                        y: position.y - origin.y,
                    },
                    width: node.width,
                    height: node.height,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let mut external = Vec::new();
        for edge in &cluster.abductions {
            let opposite = if edge.current_source == endpoint {
                edge.current_target
            } else {
                edge.current_source
            };
            let node = slots.get(&opposite).copied().ok_or(Error::InvalidGraph)?;
            if !external.contains(&node) {
                external.push(node);
            }
        }
        refinements.push(ClusterRefinement {
            vessel: slots.get(&endpoint).copied().ok_or(Error::InvalidGraph)?,
            arrangement: cluster.arrangement,
            desired: cluster.desired_arrangement,
            external,
            members,
            padding: cluster.padding,
        });
    }
    Ok(refinements)
}

fn refinement_incidence(workspace: &ClusterWorkspace) -> Result<Vec<Vec<usize>>, Error> {
    // Tree reconnection appends incident edges in preorder. The owning graph
    // later appends the same edges in its separate tree journal order.
    let edge_slots: HashMap<_, _> = workspace
        .edges
        .iter()
        .enumerate()
        .map(|(slot, &edge)| (edge, slot))
        .collect();
    workspace
        .nodes
        .iter()
        .map(|&endpoint| {
            workspace
                .node(endpoint)
                .incident
                .iter()
                .map(|edge| edge_slots.get(edge).copied().ok_or(Error::InvalidGraph))
                .collect()
        })
        .collect()
}

pub(crate) struct Placement {
    pub workspace: ClusterWorkspace,
    pub attachments: Vec<TreeAttachment>,
    tree_sentinels: Vec<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeRoutingCapture {
    planned: Vec<tree_routes::Path>,
    fixed_routes: Vec<FixedRouteCapture>,
    selected_routes: Vec<FixedRouteCapture>,
    dejittered_nodes: Vec<NodeGeometry>,
    dejittered_routes: Vec<FixedRouteCapture>,
    routed_again: Vec<FixedRouteCapture>,
    balanced_routes: Vec<FixedRouteCapture>,
    rejoined_routes: Vec<FixedRouteCapture>,
}

#[derive(Serialize)]
struct FixedRouteCapture {
    edge: usize,
    points: Vec<Point>,
}

/// Captures tree edge geometry before search routes the connector and core.
///
/// # Errors
/// Returns measured placement, visibility-graph and malformed tree topology errors.
pub fn tree_routing_checkpoint(input: &Graph, seed: i64) -> Result<TreeRoutingCapture, Error> {
    let mut graph = LayoutGraph::translate(input)?;
    graph.prescale();
    let mut placed = place(&graph, seed, |_| {})?;
    prepare_routing(&graph, &mut placed, |_, _| {}, |_| {})?;
    let mut paths = Vec::new();
    let mut fixed_routes = Vec::new();
    let mut selected = route_initial(&graph, &placed, |planned, fixed, visibility| {
        paths = planned.to_vec();
        fixed_routes = fixed
            .iter()
            .map(|(edge, vertices)| FixedRouteCapture {
                edge: *edge,
                points: vertices
                    .iter()
                    .map(|&index| visibility.vertices[index].point)
                    .collect(),
            })
            .collect();
    })?;
    let selected_routes = materialized_capture(&selected);
    let changed = dejitter_initial_routes(&graph, &mut placed, &mut selected)?;
    let dejittered_nodes = positions(&placed.workspace)?;
    let dejittered_routes = materialized_capture(&selected);
    if changed {
        selected = route_initial(&graph, &placed, |_, _, _| {})?;
    }
    let routed_again = materialized_capture(&selected);
    let mut balanced = balance_initial_routes(&graph, &placed, &selected)?;
    let balanced_routes = route_capture(&balanced);
    fix_cluster_route_branches(&placed, &mut balanced)?;
    Ok(TreeRoutingCapture {
        planned: paths,
        fixed_routes,
        selected_routes,
        dejittered_nodes,
        dejittered_routes,
        routed_again,
        balanced_routes,
        rejoined_routes: route_capture(&balanced),
    })
}

fn materialized_capture(routes: &[MaterializedRoute]) -> Vec<FixedRouteCapture> {
    routes
        .iter()
        .map(|route| FixedRouteCapture {
            edge: route.edge,
            points: route.points.clone(),
        })
        .collect()
}

fn route_capture(layout: &Layout) -> Vec<FixedRouteCapture> {
    layout
        .edges
        .iter()
        .enumerate()
        .map(|(edge, route)| FixedRouteCapture {
            edge,
            points: route.points.clone(),
        })
        .collect()
}

/// Reconciles cluster branches in the restored workspace's node and edge order.
pub(crate) fn fix_cluster_route_branches(
    placed: &Placement,
    layout: &mut Layout,
) -> Result<(), Error> {
    let workspace = &placed.workspace;
    if workspace.clusters.is_empty() {
        return Ok(());
    }
    if layout.edges.len() != workspace.edges.len()
        || !layout
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .eq(workspace
                .nodes
                .iter()
                .map(|&node| workspace.node(node).id.to_string()))
    {
        return Err(Error::InvalidGraph);
    }
    let active: HashMap<_, _> = workspace
        .nodes
        .iter()
        .enumerate()
        .map(|(index, &node)| (node, index))
        .collect();
    let edge_slots: HashMap<_, _> = workspace
        .edges
        .iter()
        .enumerate()
        .map(|(index, &edge)| (edge, index))
        .collect();
    let mut member_clusters = vec![None; active.len()];
    for (cluster, group) in workspace.clusters.iter().enumerate() {
        for &member in &group.members {
            let slot = *active
                .get(&Endpoint::Node(member))
                .ok_or(Error::InvalidGraph)?;
            member_clusters[slot] = Some(cluster);
        }
    }
    let arrangements = workspace
        .clusters
        .iter()
        .map(|group| (group.arrangement == group.desired_arrangement).then_some(group.arrangement))
        .collect::<Vec<_>>();
    let edge_owners = workspace
        .edges
        .iter()
        .map(|&edge| {
            let (from, to) = workspace.endpoints[edge];
            Ok([
                *active.get(&from).ok_or(Error::InvalidGraph)?,
                *active.get(&to).ok_or(Error::InvalidGraph)?,
            ])
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let incident = workspace
        .nodes
        .iter()
        .map(|&node| {
            workspace
                .node(node)
                .incident
                .iter()
                .map(|edge| edge_slots.get(edge).copied().ok_or(Error::InvalidGraph))
                .collect::<Result<Vec<_>, Error>>()
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let mut paths: Vec<_> = layout
        .edges
        .iter()
        .map(|edge| edge.points.clone())
        .collect();
    fix_cluster_edge_branching(
        &layout.nodes,
        BranchTopology {
            edge_owners: &edge_owners,
            incident: &incident,
            member_clusters: &member_clusters,
            arrangements: &arrangements,
        },
        &mut paths,
        &mut 50_000_000,
    )?;
    for (edge, path) in layout.edges.iter_mut().zip(paths) {
        edge.points = path;
    }
    Ok(())
}

/// Applies corridor balance to already selected ordinates. An edge incident
/// to a detached tree member remains fixed even if ordinary search routed it.
pub(crate) fn balance_initial_routes(
    graph: &LayoutGraph,
    placed: &Placement,
    routes: &[MaterializedRoute],
) -> Result<Layout, Error> {
    let projection = Projection::new(graph, &placed.workspace)?;
    let mut paths = vec![None; placed.workspace.edges.len()];
    for route in routes {
        let path = paths.get_mut(route.edge).ok_or(Error::InvalidGraph)?;
        if path.replace(route.points.clone()).is_some() {
            return Err(Error::InvalidGraph);
        }
    }
    let nodes = positions(&placed.workspace)?;
    let edges = projection
        .graph
        .edges
        .iter()
        .zip(paths)
        .map(|(edge, points)| {
            Ok(EdgeGeometry {
                id: edge.id.clone(),
                points: points.ok_or(Error::InvalidGraph)?,
                label: None,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let members: HashSet<_> = placed
        .attachments
        .iter()
        .map(|tree| Endpoint::Node(tree.node))
        .collect();
    let fixed: Vec<_> = placed
        .workspace
        .edges
        .iter()
        .map(|&edge| {
            let (source, target) = placed.workspace.endpoints[edge];
            members.contains(&source) || members.contains(&target)
        })
        .collect();
    let mut layout = Layout { nodes, edges };
    crate::balance::balance_routes_with_tree_edges(&projection.graph, &mut layout, &fixed)?;
    Ok(layout)
}

/// Routes the padded ordinary component. Each returned edge index indexes
/// the workspace's restored edge order. Returned paths retain routing order.
pub(crate) fn route_initial(
    graph: &LayoutGraph,
    placed: &Placement,
    observe: impl FnOnce(&[tree_routes::Path], &[(usize, Vec<usize>)], &LinkedVisibility),
) -> Result<Vec<MaterializedRoute>, Error> {
    let first = *placed
        .workspace
        .nodes
        .first()
        .ok_or(Error::UnsupportedGraph)?;
    let routing_order = connected_nodes(&placed.workspace, first)?;
    let nodes = ordered_positions(&placed.workspace, &routing_order)?;
    let slots: HashMap<_, _> = routing_order
        .iter()
        .enumerate()
        .map(|(index, &node)| (node, index))
        .collect();
    let edge_owners: Vec<_> = placed
        .workspace
        .edges
        .iter()
        .map(|&edge| {
            let (source, target) = placed.workspace.endpoints[edge];
            [slots[&source], slots[&target]]
        })
        .collect();
    let connectors = route_connectors(graph, placed, &slots)?;
    let clusters = placed
        .workspace
        .clusters
        .iter()
        .map(|cluster| {
            cluster
                .members
                .iter()
                .map(|&member| {
                    slots
                        .get(&Endpoint::Node(member))
                        .copied()
                        .ok_or(Error::InvalidGraph)
                })
                .collect::<Result<Vec<_>, Error>>()
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let (visibility, planned) =
        rectangular_grouped_visibility(&nodes, &edge_owners, 0, &connectors, &clusters)?;
    let fixed = tree_routes::trace_fixed(&visibility, &planned, &edge_owners);
    observe(&planned, &fixed, &visibility);
    let cluster_nodes = clusters.iter().flatten().copied().collect::<HashSet<_>>();
    let edges: Vec<_> = placed
        .workspace
        .edges
        .iter()
        .zip(&edge_owners)
        .map(|(&slot, &owners)| {
            let edge = &graph.edges[slot];
            OrdinaryEdge {
                owners,
                arrowheads: [edge.source_arrow, edge.target_arrow]
                    .map(|present| if present { "triangle" } else { "none" }.into()),
                appearance: Appearance::default(),
                invisible: false,
            }
        })
        .collect();
    let weights = Weights::from_graph(&nodes, &edge_owners)?;
    let labels = vec![None; nodes.len()];
    let mut search = FlatSearch::new(&visibility, &nodes, &labels, weights)?;
    search.set_clusters(
        clusters
            .into_iter()
            .zip(&placed.workspace.clusters)
            .map(|(members, cluster)| RoutingCluster {
                members,
                arrangement: cluster.arrangement,
                desired: cluster.desired_arrangement,
            })
            .collect(),
    )?;
    let seeds: Vec<_> = fixed
        .iter()
        .map(|(edge, vertices)| FixedPath::Tree {
            edge: *edge,
            vertices,
        })
        .collect();
    let node_ids: Vec<_> = routing_order
        .iter()
        .map(|&node| placed.workspace.node(node).id)
        .collect();
    let mut work = 68_000_000;
    let selected = search
        .select_flavor_with_topology(&node_ids, &edges, &seeds, &cluster_nodes, &mut work)?
        .ok_or(Error::UnsupportedGraph)?;
    search.materialize_selected_routes(&selected, &edges, &mut work)
}

pub(crate) fn route_connectors(
    graph: &LayoutGraph,
    placed: &Placement,
    slots: &HashMap<Endpoint, usize>,
) -> Result<Vec<tree_routes::Connector>, Error> {
    let detached = graph.tree_preprocess()?;
    let mut edge_slots = vec![None; graph.edges.len()];
    for (slot, &edge) in placed.workspace.edges.iter().enumerate() {
        edge_slots[edge] = Some(slot);
    }
    tree_route_connectors(
        graph,
        &detached,
        &placed.workspace,
        &placed.attachments,
        slots,
        &edge_slots,
    )
}

pub(super) fn tree_route_connectors(
    graph: &LayoutGraph,
    detached: &super::tree_preprocess::TreePreprocess,
    workspace: &ClusterWorkspace,
    attachments: &[TreeAttachment],
    slots: &HashMap<Endpoint, usize>,
    edge_slots: &[Option<usize>],
) -> Result<Vec<tree_routes::Connector>, Error> {
    let attached: HashMap<_, _> = attachments
        .iter()
        .map(|tree| (Endpoint::Node(tree.node), tree))
        .collect();
    let mut connectors = Vec::with_capacity(attached.len());
    for (end, tree) in attached {
        let (from, to) = workspace.endpoints[tree.edge];
        let edge = &graph.edges[tree.edge];
        let (parent, from_child, parent_arrow) = if from == end {
            (to, true, edge.target_arrow)
        } else if to == end {
            (from, false, edge.source_arrow)
        } else {
            return Err(Error::InvalidGraph);
        };
        let isolated_sentinel = if let Endpoint::Node(index) = parent {
            graph.nodes[index].children.is_empty()
                && workspace.node(parent).incident.iter().all(|&incident| {
                    detached.tree_roots[index]
                        .iter()
                        .any(|&root| detached.members[root].sentinel_edge == Some(incident))
                })
        } else {
            false
        };
        connectors.push(tree_routes::Connector {
            edge: edge_slots[tree.edge].ok_or(Error::InvalidGraph)?,
            parent: *slots.get(&parent).ok_or(Error::InvalidGraph)?,
            child: slots[&end],
            orientation: tree.orientation,
            from_child,
            parent_arrow,
            fixed: detached.members[tree.node].parent.is_some() || isolated_sentinel,
        });
    }
    connectors.sort_unstable_by_key(|connector| connector.child);
    Ok(connectors)
}

pub(crate) fn place(
    graph: &LayoutGraph,
    seed: i64,
    mut observe: impl FnMut(&ClusterWorkspace),
) -> Result<Placement, Error> {
    let (mut owner, mut component, detached) = local_component(graph, seed)?;
    let singleton = owner.nodes.len() == 1;
    if singleton {
        let endpoint = component.nodes[0];
        component.node_mut(endpoint).position = Some(Point { x: 0.0, y: 0.0 });
    } else {
        let projection = Projection::new(graph, &component)?;
        let links = initial_cluster_links(&mut component)?;
        let bodies = optimize_sized_with_cluster_candidates(
            &projection.graph,
            seed,
            projection.order(),
            &links,
        )?;
        apply_positions(&mut component, &bodies)?;
    }
    synchronize_clusters(&mut component)?;
    observe(&component);

    let mut trees = place_ordinary_trees(graph, &detached, &mut component, None, false)?;
    observe(&component);
    let projection = Projection::new(graph, &component)?;
    let mut bodies = positions(&component)?;
    let axes = direct_flat_component_for_trial(
        &projection.graph,
        &mut bodies,
        &mut OrientationTrial::default(),
    )?;
    for attachment in &mut trees.attachments {
        attachment.mirror(axes);
    }
    let mut components = [bodies];
    if !singleton {
        combine_flat_components(&projection.graph, &mut components)?;
    }
    let [bodies] = components;
    apply_positions(&mut component, &bodies)?;
    synchronize_clusters(&mut component)?;

    owner.authored = component.authored;
    owner.clusters = component.clusters;
    owner.containers = component.containers;
    if singleton {
        // placeNodes gives its graph directly to trees.Place for a singleton.
        // The returned local preorder is already the owning graph's order.
        owner.nodes = component.nodes;
        owner.edges = component.edges;
    } else {
        for attachment in &trees.attachments {
            let node = Endpoint::Node(attachment.node);
            owner.nodes.push(node);
            owner.edges.push(attachment.edge);
        }
    }
    let tree_sentinels = owner
        .nodes
        .iter()
        .map(
            |&node| matches!(node, Endpoint::Node(index) if !detached.tree_roots[index].is_empty()),
        )
        .collect();
    Ok(Placement {
        workspace: owner,
        attachments: trees.attachments,
        tree_sentinels,
    })
}

/// Captures candidates from the first sized move of the collapsed placement core.
///
/// # Errors
/// Rejects unsupported preprocessing or exhausted optimization work.
pub fn first_candidates_checkpoint(input: &Graph, seed: i64) -> Result<SizedCandidates, Error> {
    let (projection, links) = checkpoint_inputs(input, seed)?;
    first_sized_candidates_with_clusters(&projection.graph, seed, projection.order(), &links)
}

/// Records each sized pass and compaction of the collapsed placement core.
///
/// # Errors
/// Rejects unsupported preprocessing or exhausted optimization work.
pub fn sized_phase_checkpoint(input: &Graph, seed: i64) -> Result<Vec<SizedStep>, Error> {
    let (projection, links) = checkpoint_inputs(input, seed)?;
    sized_phase_snapshots_with_clusters(&projection.graph, seed, projection.order(), &links)
}

fn checkpoint_inputs(
    input: &Graph,
    seed: i64,
) -> Result<(Projection, Vec<Option<ClusterLink>>), Error> {
    let mut graph = LayoutGraph::translate(input)?;
    graph.prescale();
    let (_, mut component, _) = local_component(&graph, seed)?;
    let projection = Projection::new(&graph, &component)?;
    let links = initial_cluster_links(&mut component)?;
    Ok((projection, links))
}

fn local_component(
    graph: &LayoutGraph,
    seed: i64,
) -> Result<
    (
        ClusterWorkspace,
        ClusterWorkspace,
        super::tree_preprocess::TreePreprocess,
    ),
    Error,
> {
    if graph.nodes.len() != graph.roots.len()
        || graph.nodes.iter().any(|node| node.shape != Shape::Square)
        || graph.edges.iter().any(|edge| edge.from == edge.to)
    {
        return Err(Error::UnsupportedGraph);
    }
    let detached = graph.tree_preprocess()?;
    let mut random = GoRand::new(seed);
    let owner = ClusterWorkspace::collapse(graph, &detached, &[], seed, &mut random)?;
    let mut component = owner.clone();
    let first = *owner.containers[0].first().ok_or(Error::UnsupportedGraph)?;
    component.nodes = connected_nodes(&owner, first)?;

    Ok((owner, component, detached))
}

pub(super) fn initial_cluster_links(
    component: &mut ClusterWorkspace,
) -> Result<Vec<Option<ClusterLink>>, Error> {
    // Build measured member offsets at a temporary origin. The sized pass
    // translates them with the vessel on every candidate evaluation.
    for cluster in &mut component.clusters {
        cluster.vessel.position = Some(Point { x: 0.0, y: 0.0 });
    }
    synchronize_clusters(component)?;
    cluster_links(component)
}

// Reachability visits adjacency in source incidence order, while the projected
// component keeps the owning graph's order for edges and container siblings.
pub(crate) fn connected_nodes(
    workspace: &ClusterWorkspace,
    first: Endpoint,
) -> Result<Vec<Endpoint>, Error> {
    let mut nodes = vec![first];
    let mut seen = HashSet::from([first]);
    let mut cursor = 0;
    while let Some(&node) = nodes.get(cursor) {
        for &edge in &workspace.node(node).incident {
            let (from, to) = workspace.endpoints[edge];
            let other = if node == from { to } else { from };
            if seen.insert(other) {
                nodes.push(other);
            }
        }
        cursor += 1;
    }
    if nodes.len() != workspace.nodes.len() {
        return Err(Error::UnsupportedGraph);
    }
    Ok(nodes)
}

pub(super) struct Projection {
    pub graph: Graph,
    obstacles: Vec<usize>,
    entities: Vec<usize>,
}

impl Projection {
    pub(super) fn new(graph: &LayoutGraph, workspace: &ClusterWorkspace) -> Result<Self, Error> {
        let slots: HashMap<_, _> = workspace
            .nodes
            .iter()
            .enumerate()
            .map(|(index, &node)| (node, index))
            .collect();
        let id = |endpoint| workspace.node(endpoint).id.to_string();
        let nodes = workspace
            .nodes
            .iter()
            .map(|&endpoint| {
                let node = workspace.node(endpoint);
                Node {
                    id: id(endpoint),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".into(),
                    width: node.width,
                    height: node.height,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                }
            })
            .collect();
        let edges = workspace
            .edges
            .iter()
            .map(|&index| {
                let edge = &graph.edges[index];
                let (from, to) = workspace.endpoints[index];
                if !slots.contains_key(&from) || !slots.contains_key(&to) {
                    return Err(Error::InvalidGraph);
                }
                let (label, label_width, label_height) =
                    edge.label.as_ref().map_or_else(Default::default, |label| {
                        (label.text.clone(), label.width, label.height)
                    });
                Ok(Edge {
                    id: edge.id.to_string(),
                    source: id(from),
                    target: id(to),
                    source_arrow: edge.source_arrow,
                    target_arrow: edge.target_arrow,
                    label,
                    label_width,
                    label_height,
                })
            })
            .collect::<Result<_, _>>()?;
        let mut entities: Vec<_> = (0..workspace.nodes.len()).collect();
        entities.sort_unstable_by_key(|&index| workspace.node(workspace.nodes[index]).id);
        let obstacles = workspace.containers[0]
            .iter()
            .filter_map(|node| slots.get(node).copied())
            .collect();
        let direction = graph.direction.map(|direction| {
            match direction {
                Direction::Top => "BT",
                Direction::Right => "LR",
                Direction::Bottom => "TB",
                Direction::Left => "RL",
            }
            .to_owned()
        });
        Ok(Self {
            graph: Graph {
                direction,
                nodes,
                edges,
            },
            obstacles,
            entities,
        })
    }

    pub(super) fn order(&self) -> PlacementOrder<'_> {
        PlacementOrder {
            obstacles: &self.obstacles,
            entities: &self.entities,
        }
    }
}

pub(super) fn positions(workspace: &ClusterWorkspace) -> Result<Vec<NodeGeometry>, Error> {
    ordered_positions(workspace, &workspace.nodes)
}

fn ordered_positions(
    workspace: &ClusterWorkspace,
    order: &[Endpoint],
) -> Result<Vec<NodeGeometry>, Error> {
    order
        .iter()
        .map(|&endpoint| {
            let node = workspace.node(endpoint);
            let Point { x, y } = node.position.ok_or(Error::InvalidGraph)?;
            Ok(NodeGeometry {
                id: node.id.to_string(),
                x,
                y,
                width: node.width,
                height: node.height,
            })
        })
        .collect()
}

pub(super) fn apply_positions(
    workspace: &mut ClusterWorkspace,
    bodies: &[NodeGeometry],
) -> Result<(), Error> {
    if workspace.nodes.len() != bodies.len() {
        return Err(Error::InvalidGraph);
    }
    for (index, body) in bodies.iter().enumerate() {
        let endpoint = workspace.nodes[index];
        let node = workspace.node_mut(endpoint);
        if node.id.to_string() != body.id {
            return Err(Error::InvalidGraph);
        }
        node.position = Some(Point {
            x: body.x,
            y: body.y,
        });
        node.width = body.width;
        node.height = body.height;
    }
    Ok(())
}

pub(super) fn synchronize_clusters(workspace: &mut ClusterWorkspace) -> Result<(), Error> {
    for index in 0..workspace.clusters.len() {
        workspace.arrange_members(index)?;
    }
    Ok(())
}

pub(super) fn cluster_links(
    workspace: &ClusterWorkspace,
) -> Result<Vec<Option<ClusterLink>>, Error> {
    let nodes: HashMap<_, _> = workspace
        .nodes
        .iter()
        .enumerate()
        .map(|(index, &node)| (node, index))
        .collect();
    let mut links = HashMap::new();
    for (index, cluster) in workspace.clusters.iter().enumerate() {
        let vessel = Endpoint::Vessel(index);
        let vessel_slot = nodes.get(&vessel).copied().ok_or(Error::InvalidGraph)?;
        let origin = cluster.vessel.position.ok_or(Error::InvalidGraph)?;
        let mut external = Vec::new();
        for edge in &cluster.abductions {
            let opposite = match (edge.original_source, edge.original_target) {
                (Some(_), None) => edge.current_target,
                (None, Some(_)) => edge.current_source,
                _ => return Err(Error::UnsupportedGraph),
            };
            if !external.contains(&opposite) {
                external.push(opposite);
            }
        }
        for edge in &cluster.abductions {
            let (member, opposite) = match (edge.original_source, edge.original_target) {
                (Some(member), None) => (member, edge.current_target),
                (None, Some(member)) => (member, edge.current_source),
                _ => return Err(Error::UnsupportedGraph),
            };
            if matches!(opposite, Endpoint::Vessel(_)) {
                return Err(Error::UnsupportedGraph);
            }
            let member = workspace.node(member);
            let position = member.position.ok_or(Error::InvalidGraph)?;
            let other_external = if let [first, second] = external.as_slice() {
                nodes
                    .get(if *first == opposite { second } else { first })
                    .copied()
            } else {
                None
            };
            let previous = links.insert(
                edge.edge,
                ClusterLink {
                    member: member.id,
                    vessel: vessel_slot,
                    arrangement: cluster.arrangement,
                    member_offset: Point {
                        x: position.x - origin.x,
                        y: position.y - origin.y,
                    },
                    member_width: member.width,
                    member_height: member.height,
                    other_external,
                },
            );
            if previous.is_some() {
                return Err(Error::UnsupportedGraph);
            }
        }
    }
    Ok(workspace
        .edges
        .iter()
        .map(|edge| links.get(edge).copied())
        .collect())
}
