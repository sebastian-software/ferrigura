// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go and internal/placement/dejitter.go.

use super::{Placement, Projection, apply_positions, positions};
use crate::layout_graph::LayoutGraph;
use crate::layout_graph::leaf_clusters::Endpoint;
use crate::ovg_seed::flat_search::MaterializedRoute;
use crate::sizeless::dejitter::{DejitterTopology, dejitter_with_topology};
use crate::{Error, Point};
use std::collections::HashMap;

/// Moves eligible external bodies using their restored incidents and routes.
/// A caller reruns edge routing if this stage accepts a geometry change.
pub(crate) fn dejitter_initial_routes(
    graph: &LayoutGraph,
    placed: &mut Placement,
    routes: &mut [MaterializedRoute],
) -> Result<bool, Error> {
    let workspace = &placed.workspace;
    let projection = Projection::new(graph, workspace)?;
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
    let owners = workspace
        .edges
        .iter()
        .map(|&edge| {
            let (from, to) = workspace.endpoints[edge];
            [active[&from], active[&to]]
        })
        .collect::<Vec<_>>();
    let incidence = workspace
        .nodes
        .iter()
        .map(|&node| {
            workspace
                .node(node)
                .incident
                .iter()
                .map(|edge| edge_slots[edge])
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut cluster_nodes = vec![false; workspace.nodes.len()];
    let mut tree_nodes = cluster_nodes.clone();
    for &node in workspace
        .clusters
        .iter()
        .flat_map(|cluster| &cluster.members)
    {
        cluster_nodes[active[&Endpoint::Node(node)]] = true;
    }
    for tree in &placed.attachments {
        tree_nodes[active[&Endpoint::Node(tree.node)]] = true;
    }
    let mut paths: Vec<Vec<Point>> = vec![Vec::new(); workspace.edges.len()];
    for route in &*routes {
        let path = paths.get_mut(route.edge).ok_or(Error::InvalidGraph)?;
        if !path.is_empty() || route.points.len() < 2 {
            return Err(Error::InvalidGraph);
        }
        path.clone_from(&route.points);
    }
    let mut nodes = positions(workspace)?;
    let node_order = (0..nodes.len()).collect::<Vec<_>>();
    let changed = dejitter_with_topology(
        &projection.graph,
        &owners,
        &node_order,
        &mut nodes,
        &mut paths,
        DejitterTopology {
            separate_loop_corners: false,
            cluster_nodes: &cluster_nodes,
            tree_nodes: &tree_nodes,
            incident_order: Some(&incidence),
        },
    )?;
    if changed {
        apply_positions(&mut placed.workspace, &nodes)?;
        for route in routes {
            route.points = std::mem::take(&mut paths[route.edge]);
        }
    }
    Ok(changed)
}
