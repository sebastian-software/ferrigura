// SPDX-License-Identifier: MPL-2.0

//! Diagnostic adapters for the earlier positioned-component pipeline.

use std::collections::HashMap;

use serde::Serialize;

use super::{
    LayoutGraph, RoutingCluster, cluster_workspace, compound_placement, hierarchy_preprocess,
    leaf_clusters, ordinary_placement, tree_preprocess,
};
use crate::{Error, Graph, NodeGeometry};

pub(crate) use super::compound_placement::orientation::OrientationTrial;
pub(crate) use super::compound_placement::routing::CompoundRoutingOrder;
pub use super::compound_placement::{FittedContainer, PlacedBody, PlacedContainer};

pub use super::cluster_workspace::Capture as ClusterPlacementCapture;
pub use super::ordinary_placement::checkpoint as ordinary_placement_checkpoint;
pub use super::ordinary_placement::first_candidates_checkpoint as cluster_sized_candidates_checkpoint;
pub use super::ordinary_placement::sized_phase_checkpoint as cluster_sized_phase_checkpoint;
pub use super::ordinary_placement::tree_routing_checkpoint as ordinary_tree_routing_checkpoint;
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::ordinary_trees::proof::{
    CoreCapture as TreeCoreCapture, PlacedCapture as TreePlacementCapture,
    checkpoint as tree_placement_checkpoint,
};

/// Captures the translated graph or its first placement stage for parity replay.
///
/// # Errors
/// Returns the same errors as measured input translation.
pub fn checkpoint(graph: &Graph, prescale: bool) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    if prescale {
        graph.prescale();
    }
    Ok(graph)
}

/// Captures hierarchy candidates and projected scopes from measured workspace
/// topology before any sequence or tree rewrite.
///
/// # Errors
/// Returns the same errors as measured input translation.
pub fn hierarchy_preprocess_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let graph = LayoutGraph::translate(graph)?;
    Ok(graph.hierarchy_preprocess())
}

/// Captures active placement order and the detached trees after preprocessing.
/// # Errors
/// Returns measured translation, graph invariant or work-limit errors.
pub fn tree_preprocess_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    #[derive(Serialize)]
    struct Checkpoint {
        tree: tree_preprocess::Capture,
        hierarchy: hierarchy_preprocess::HierarchyPreprocess,
    }

    let graph = LayoutGraph::translate(graph)?;
    let trees = graph.tree_preprocess()?;
    Ok(Checkpoint {
        tree: trees.capture(&graph),
        hierarchy: graph.hierarchy_for(&trees),
    })
}

/// Captures the initialized flat cluster workspace in solver order.
/// # Errors
/// Returns measured translation, tree preprocessing, or clustering failures.
pub fn cluster_workspace_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<ClusterPlacementCapture, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let mut random = crate::go_rand::GoRand::new(seed);
    let workspace =
        cluster_workspace::ClusterWorkspace::collapse(&graph, &trees, &[], seed, &mut random)?;
    Ok(workspace.capture(&graph))
}

/// Replays placed leaf cluster cleanup using the supplied placement stage.
/// # Errors
/// Rejects invalid graph identities or inconsistent measured workspaces.
pub fn cluster_cleanup_checkpoint(
    graph: &Graph,
    seed: i64,
    placed: ClusterPlacementCapture,
) -> Result<ClusterPlacementCapture, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let mut random = crate::go_rand::GoRand::new(seed);
    let mut workspace =
        cluster_workspace::ClusterWorkspace::collapse(&graph, &trees, &[], seed, &mut random)?;
    workspace.apply_placement_capture(&graph, placed)?;
    workspace.expand()?;
    Ok(workspace.capture(&graph))
}

/// Captures measured leaf cluster admission and endpoint rebinding.
/// # Errors
/// Returns measured translation, tree preprocessing, or work-limit errors.
pub fn leaf_cluster_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let state = graph.leaf_clusters(&trees, &[])?;
    Ok(state.capture(&graph))
}

/// Captures recursive child order and shared-uncle proximity hints for rectangular scopes.
///
/// # Errors
/// Rejects invalid measurements and scopes requiring tree, cluster, or hierarchy placement.
pub fn compound_placement_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    compound_placement::checkpoint(&graph, None)
}

/// Replays compound placement through assignment of child proximity hints,
/// passing the footprint of each already fitted scope into its siblings.
/// # Errors
/// Rejects invalid scoped measurements or unsupported compound topology.
pub fn compound_herd_checkpoint(
    graph: &Graph,
    fitted: &[FittedContainer],
) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    compound_placement::checkpoint(&graph, Some(fitted))
}

/// Fits automatic rectangular frames to the combined bodies in each local scope.
///
/// # Errors
/// Rejects unsupported shapes, loop reserves, and invalid scoped bodies.
pub fn compound_fitting_checkpoint(
    graph: &Graph,
    placed: &[PlacedContainer],
) -> Result<Vec<FittedContainer>, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    compound_placement::fitting::fit_all(&graph, placed)
}

/// Solves leaf scopes from measured input through local packing and frame fitting.
/// # Errors
/// Rejects topology outside ordinary rectangular compound placement or exhausted work.
pub fn compound_leaf_layout_checkpoint(
    graph: &Graph,
    seed: i64,
    positioned_frames: &[PlacedBody],
) -> Result<impl Serialize, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    compound_placement::leaf::place_all(graph, &translated, seed, positioned_frames)
}

/// Places rectangular nested scopes from measured input before global refinement.
///
/// # Errors
/// Rejects unsupported shapes, other grouping phases, or exhausted placement work.
pub fn compound_node_placement_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    Ok(compound_placement::workspace::place_all(
        graph,
        &translated,
        seed,
        &mut OrientationTrial::default(),
    )?
    .scopes)
}

/// Captures the installed clusters and active bodies after compound placement.
///
/// # Errors
/// Rejects unsupported grouping and invalid or exhausted placement work.
pub fn grouped_compound_placement_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let topology = translated.tree_preprocess()?;
    let (_, grouped) = compound_placement::workspace::place_grouped(
        &translated,
        &topology,
        seed,
        &mut OrientationTrial::default(),
    )?;
    Ok(grouped.capture(&translated))
}

pub(crate) fn wrap_compound_frame(graph: &LayoutGraph, frame: usize, nodes: &mut [NodeGeometry]) {
    compound_placement::fitting::wrap(graph, frame, nodes);
}

pub(crate) fn compound_frame_padding(
    graph: &LayoutGraph,
    index: usize,
    body: &NodeGeometry,
) -> [f64; 4] {
    compound_placement::fitting::padding(&graph.nodes[index], [body.width, body.height])
}

pub(crate) fn compound_frame_inside(
    graph: &LayoutGraph,
    index: usize,
    body: &NodeGeometry,
) -> crate::Point {
    let padding = compound_frame_padding(graph, index, body);
    let [x, y] = compound_placement::fitting::inside_origin(body.x, body.y, padding);
    crate::Point { x, y }
}

pub(crate) fn compound_child_fit_shift(
    graph: &LayoutGraph,
    frame: usize,
    nodes: &[NodeGeometry],
) -> crate::Point {
    compound_placement::fitting::child_fit_shift(graph, frame, nodes)
}

/// Records native routing order using canonical node and edge slots.
///
/// # Errors
/// Rejects compound topology that requires an unported grouping stage.
pub fn compound_routing_order_checkpoint(graph: &Graph) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    CompoundRoutingOrder::new(&graph)
}

/// Records the routing inventory of a fully refined grouped compound seed.
///
/// # Errors
/// Rejects unsupported grouping and invalid or exhausted placement work.
#[doc(hidden)]
pub fn grouped_compound_routing_order_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    let mut graph = LayoutGraph::translate(graph)?;
    graph.prescale();
    let (mut grouped, _) =
        refine_grouped_compound(&graph, seed, false, &mut OrientationTrial::default())?;
    let topology = graph.tree_preprocess()?;
    CompoundRoutingOrder::restored_grouped(&graph, topology, &mut grouped)
}

/// Returns positioned rectangular compound bodies at the routing boundary,
/// in D2 authored traversal order.
///
/// # Errors
/// Rejects unsupported compound grouping or packing, invalid input, or exhausted work.
pub fn compound_routing_bodies(graph: &Graph, seed: i64) -> Result<Vec<NodeGeometry>, Error> {
    compound_routing_bodies_for_trial(graph, seed, &mut OrientationTrial::default())
}

pub(crate) fn compound_routing_bodies_for_trial(
    graph: &Graph,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<Vec<NodeGeometry>, Error> {
    Ok(refined_compound(graph, seed, false, orientation)?.0)
}

/// Records the optional source-orientation attempt up to the routing boundary.
///
/// # Errors
/// Rejects unsupported compound grouping or packing, invalid input, or exhausted work.
pub fn compound_source_trial_checkpoint(
    graph: &Graph,
    seed: i64,
    turn_horizontal_sources: bool,
) -> Result<impl Serialize, Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SourceTrial {
        eligible: bool,
        nodes: Vec<NodeGeometry>,
    }
    let mut orientation = OrientationTrial {
        turn_horizontal_sources,
        ..OrientationTrial::default()
    };
    let nodes = compound_routing_bodies_for_trial(graph, seed, &mut orientation)?;
    Ok(SourceTrial {
        eligible: orientation.source_eligible,
        nodes,
    })
}

/// Records the global stages after recursively placing authored scopes.
///
/// # Errors
/// Rejects unsupported compound grouping or packing, invalid input, or exhausted work.
pub fn compound_refinement_checkpoint(graph: &Graph, seed: i64) -> Result<impl Serialize, Error> {
    refined_compound(graph, seed, true, &mut OrientationTrial::default())?
        .1
        .ok_or(Error::InvalidGraph)
}

fn refined_compound(
    graph: &Graph,
    seed: i64,
    trace: bool,
    orientation: &mut OrientationTrial,
) -> Result<
    (
        Vec<NodeGeometry>,
        Option<crate::sizeless::CompoundSwapCheckpoint>,
    ),
    Error,
> {
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let placed = compound_placement::workspace::place_all(graph, &translated, seed, orientation)?;
    let root = placed.scopes.last().ok_or(Error::InvalidGraph)?;
    let bodies: HashMap<_, _> = root.nodes.iter().map(|node| (node.id, node)).collect();
    let nodes = translated
        .nodes
        .iter()
        .map(|node| {
            let body = bodies.get(&node.id).ok_or(Error::InvalidGraph)?;
            Ok(NodeGeometry {
                id: graph.nodes[node.input_index].id.clone(),
                x: body.position.x,
                y: body.position.y,
                width: body.width,
                height: body.height,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    crate::sizeless::refine_compound(
        graph,
        &translated,
        &nodes,
        crate::sizeless::CompoundProximity {
            nears: placed.nears,
            herd_fences: placed.herd_fences,
        },
        crate::sizeless::CompoundGroups::default(),
        trace,
        orientation,
    )
}

/// Records the placed and restored geometry of one grouped compound seed.
///
/// # Errors
/// Rejects unsupported grouping and invalid or exhausted placement work.
pub fn grouped_compound_refinement_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<impl Serialize, Error> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Capture {
        refinement: crate::sizeless::CompoundSwapCheckpoint,
        cleanup: ClusterPlacementCapture,
        routing_ready: ClusterPlacementCapture,
    }
    let mut translated = LayoutGraph::translate(graph)?;
    translated.prescale();
    let (mut grouped, refinement) =
        refine_grouped_compound(&translated, seed, true, &mut OrientationTrial::default())?;
    grouped.expand()?;
    let cleanup = grouped.capture(&translated);
    pad_grouped_compound(&mut grouped)?;
    Ok(Capture {
        refinement: refinement.ok_or(Error::InvalidGraph)?,
        cleanup,
        routing_ready: grouped.capture(&translated),
    })
}

fn refine_grouped_compound(
    graph: &LayoutGraph,
    seed: i64,
    trace: bool,
    orientation: &mut OrientationTrial,
) -> Result<
    (
        cluster_workspace::ClusterWorkspace,
        Option<crate::sizeless::CompoundSwapCheckpoint>,
    ),
    Error,
> {
    use crate::sizeless::{CompoundGroups, CompoundProximity};
    use ordinary_placement::{
        Projection, apply_cluster_refinements, apply_positions, cluster_links, cluster_refinements,
        positions,
    };

    let topology = graph.tree_preprocess()?;
    let (placed, mut grouped) =
        compound_placement::workspace::place_grouped(graph, &topology, seed, orientation)?;
    let active = grouped.project_layout(graph)?;
    let projection = Projection::new(graph, &grouped)?;
    let bodies = positions(&grouped)?;
    let vessels: Vec<_> = grouped
        .nodes
        .iter()
        .map(|node| matches!(node, leaf_clusters::Endpoint::Vessel(_)))
        .collect();
    let mut geometry = cluster_refinements(&grouped)?;
    let mut links = cluster_links(&grouped)?;
    let (bodies, refinement) = crate::sizeless::refine_compound(
        &projection.graph,
        &active,
        &bodies,
        CompoundProximity {
            nears: placed.nears,
            herd_fences: placed.herd_fences,
        },
        CompoundGroups {
            vessels: &vessels,
            geometry: &mut geometry,
            links: &mut links,
        },
        trace,
        orientation,
    )?;
    apply_positions(&mut grouped, &bodies)?;
    apply_cluster_refinements(&mut grouped, geometry)?;
    Ok((grouped, refinement))
}

pub(crate) struct GroupedRoutingGeometry {
    pub nodes: Vec<NodeGeometry>,
    pub clusters: Vec<RoutingCluster>,
    pub order: CompoundRoutingOrder,
}

pub(crate) fn grouped_compound_routing_geometry(
    input: &Graph,
    translated: &LayoutGraph,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<GroupedRoutingGeometry, Error> {
    let (mut grouped, _) = refine_grouped_compound(translated, seed, false, orientation)?;
    let topology = translated.tree_preprocess()?;
    let order = CompoundRoutingOrder::restored_grouped(translated, topology, &mut grouped)?;
    pad_grouped_compound(&mut grouped)?;
    let nodes = grouped
        .authored
        .iter()
        .zip(&translated.nodes)
        .map(|(node, authored)| {
            let point = node.position.ok_or(Error::InvalidGraph)?;
            Ok(NodeGeometry {
                id: input.nodes[authored.input_index].id.clone(),
                x: point.x,
                y: point.y,
                width: node.width,
                height: node.height,
            })
        })
        .collect::<Result<_, _>>()?;
    grouped.clusters.sort_by_key(|cluster| cluster.vessel.id);
    let clusters = grouped
        .clusters
        .into_iter()
        .map(|cluster| RoutingCluster {
            members: cluster.members,
            arrangement: cluster.arrangement,
            desired: cluster.desired_arrangement,
        })
        .collect();
    Ok(GroupedRoutingGeometry {
        nodes,
        clusters,
        order,
    })
}

fn pad_grouped_compound(workspace: &mut cluster_workspace::ClusterWorkspace) -> Result<(), Error> {
    for node in workspace.nodes.clone() {
        let point = workspace
            .node_mut(node)
            .position
            .as_mut()
            .ok_or(Error::InvalidGraph)?;
        point.x += 1_000.0;
        point.y += 1_000.0;
    }
    Ok(())
}
