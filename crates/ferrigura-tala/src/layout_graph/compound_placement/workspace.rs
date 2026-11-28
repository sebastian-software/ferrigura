// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placement/node_placement.go.

use std::collections::HashMap;

use serde::Serialize;

use super::fitting::{fit, position_children};
use super::leaf::{LocalInputs, ScopedClusters, place_children};
use super::orientation::{OrientationTrial, orient_source_interior};
use super::trees::{RestoredScope, ScopeTrees};
use super::{FittedContainer, Herds, MAX_NEAR_WORK, PlacedBody, ScopePlan, Visit, assign_nears};
use crate::go_rand::GoRand;
use crate::layout_graph::cluster_workspace::ClusterWorkspace;
use crate::layout_graph::ordinary_placement::{
    Projection, apply_cluster_refinements, cluster_refinements, initial_cluster_links,
};
use crate::layout_graph::ordinary_trees::TreeAttachment;
use crate::layout_graph::{LayoutGraph, tree_preprocess::TreePreprocess};
use crate::sizeless::{ClusterRefinement, HerdFence};
use crate::{Error, Graph};

#[derive(Serialize)]
pub(in crate::layout_graph) struct PlacedScope {
    pub container: Option<FittedContainer>,
    pub nodes: Vec<PlacedBody>,
}

pub(in crate::layout_graph) struct PlacedWorkspace {
    pub scopes: Vec<PlacedScope>,
    pub nears: Vec<Vec<usize>>,
    pub herd_fences: Vec<Option<HerdFence>>,
    pub cluster_refinements: Vec<ClusterRefinement>,
    restored: Vec<RestoredScope>,
}

impl PlacedWorkspace {
    pub(in crate::layout_graph) fn attachments(&self) -> Vec<TreeAttachment> {
        self.restored
            .iter()
            .flat_map(|scope| scope.owner_order.iter().copied())
            .collect()
    }
}

#[derive(Default)]
struct ScopePlacement<'a> {
    clusters: ScopedClusters<'a>,
    trees: Option<&'a ScopeTrees<'a>>,
}

pub(in crate::layout_graph) fn place_all(
    input: &Graph,
    graph: &LayoutGraph,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<PlacedWorkspace, Error> {
    if graph.nodes.len() <= 1 || graph.edges.iter().any(|edge| edge.from == edge.to) {
        return Err(Error::UnsupportedGraph);
    }
    let topology = graph.tree_preprocess()?;
    let plan = ScopePlan::for_topology(graph, &topology, false)?;
    place_scopes(
        input,
        graph,
        &topology,
        &plan,
        ScopePlacement::default(),
        seed,
        orientation,
    )
}

pub(in crate::layout_graph) fn place_grouped(
    graph: &LayoutGraph,
    topology: &TreePreprocess,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<(PlacedWorkspace, ClusterWorkspace), Error> {
    let mut clusters =
        ClusterWorkspace::collapse(graph, topology, &[], seed, &mut GoRand::new(seed))?;
    if clusters.clusters.is_empty() && topology.nodes.len() == graph.nodes.len() {
        return Err(Error::UnsupportedGraph);
    }
    let active = clusters.project_layout(graph)?;
    let active_topology = TreePreprocess::from_authored(&active);
    let plan = ScopePlan::after_grouping_with_sentinels(
        &active,
        &active_topology,
        false,
        &clusters.projected_tree_sentinels(topology),
    )?;
    let projection = Projection::new(graph, &clusters)?;
    let links = initial_cluster_links(&mut clusters)?;
    let refinements = cluster_refinements(&clusters)?;
    let trees = (topology.nodes.len() != graph.nodes.len())
        .then(|| ScopeTrees::new(graph, topology, &clusters));
    let mut placed = place_scopes(
        &projection.graph,
        &active,
        &active_topology,
        &plan,
        ScopePlacement {
            clusters: ScopedClusters {
                links: &links,
                refinements: &refinements,
            },
            trees: trees.as_ref(),
        },
        seed,
        orientation,
    )?;
    let root = placed
        .scopes
        .iter()
        .find(|scope| scope.container.is_none())
        .ok_or(Error::InvalidGraph)?;
    let positions = root
        .nodes
        .iter()
        .map(|body| (body.id, body))
        .collect::<HashMap<_, _>>();
    super::trees::publish(&mut clusters, &placed.restored);
    if clusters.nodes.len() != active.nodes.len() + graph.nodes.len() - topology.nodes.len()
        || clusters.edges.len() != active.edges.len() + graph.edges.len() - topology.edges.len()
    {
        return Err(Error::InvalidGraph);
    }
    for node in clusters.nodes.clone() {
        let node = clusters.node_mut(node);
        let body = positions.get(&node.id).ok_or(Error::InvalidGraph)?;
        node.position = Some(body.position);
        node.width = body.width;
        node.height = body.height;
    }
    apply_cluster_refinements(
        &mut clusters,
        std::mem::take(&mut placed.cluster_refinements),
    )?;
    Ok((placed, clusters))
}

fn place_scopes(
    input: &Graph,
    graph: &LayoutGraph,
    topology: &TreePreprocess,
    plan: &ScopePlan,
    placement: ScopePlacement<'_>,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<PlacedWorkspace, Error> {
    let geometry = placement.trees.map(ScopeTrees::geometry).transpose()?;
    let (authored, input) = geometry
        .as_ref()
        .map_or((graph, input), |(graph, input)| (graph, input));
    let node_slots: HashMap<_, _> = authored
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let edge_slots: HashMap<_, _> = authored
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (edge.id, slot))
        .collect();
    let mut near_work = MAX_NEAR_WORK;
    let common_uncles =
        super::common_uncle::common_uncle_siblings(graph, topology, &mut near_work)?;
    let mut herds = Herds::new(graph, &node_slots, &[])?;
    let mut projected = authored.clone();
    let mut interiors = HashMap::<_, Vec<PlacedBody>>::new();
    let mut placed = Vec::new();
    let mut global_nears = vec![Vec::new(); authored.nodes.len()];
    let mut herd_fences = vec![None; authored.nodes.len()];
    let mut cluster_refinements = Vec::new();
    let mut restored = Vec::<RestoredScope>::new();
    for visit in plan.visits() {
        let Visit::Place { slot, parent } = visit else {
            continue;
        };
        let scope = &plan.scopes[slot];
        let inherited = plan.inherited(parent);
        let nears = assign_nears(graph, &node_slots, scope, inherited, &mut near_work)?;
        herds.assign(scope, inherited, &mut near_work)?;
        for edge in &scope.edges {
            let projection = &mut projected.edges[edge_slots[&edge.id]];
            projection.from = node_slots[&edge.from];
            projection.to = node_slots[&edge.to];
        }
        let local = LocalInputs {
            input,
            graph: authored,
            authored,
            node_slots: &node_slots,
            edge_slots: &edge_slots,
            interiors: &interiors,
            common_uncles: &common_uncles,
            clusters: placement.clusters,
            trees: placement.trees,
        };
        let direct = place_children(
            &LocalInputs {
                graph: &projected,
                ..local
            },
            scope,
            &nears,
            &herds,
            seed,
            orientation,
        )?;
        cluster_refinements.extend(direct.clusters);
        if let Some(trees) = placement.trees
            && !direct.mirrored_descendants.is_empty()
        {
            for attachment in restored.iter_mut().flat_map(|scope| &mut scope.owner_order) {
                if let Some(axes) = direct
                    .mirrored_descendants
                    .get(&trees.node_id(attachment.node))
                {
                    attachment.mirror(*axes);
                }
            }
        }
        if !direct.restored.members.is_empty() {
            let trees = placement.trees.ok_or(Error::InvalidGraph)?;
            let children = match scope.container {
                None => &mut projected.roots,
                Some(id) => &mut projected.nodes[node_slots[&id]].children,
            };
            children.extend(
                direct
                    .restored
                    .members
                    .iter()
                    .map(|&node| node_slots[&trees.node_id(node)]),
            );
            restored.push(direct.restored);
        }
        for hint in nears {
            global_nears[node_slots[&hint.id]]
                .extend(hint.nears.iter().map(|near| node_slots[near]));
        }
        for (id, fence) in direct.fences {
            herd_fences[node_slots[&id]] = fence;
        }
        let mut nodes = Vec::new();
        for frame in direct.bodies {
            if let Some(interior) = direct
                .mirrored
                .get(&frame.id)
                .or_else(|| interiors.get(&frame.id))
            {
                let mut contents = interior.clone();
                position_children(&projected, &node_slots, &frame, &mut contents)?;
                nodes.push(frame);
                nodes.extend(contents);
            } else {
                nodes.push(frame);
            }
        }
        orient_source_interior(
            &LocalInputs {
                graph: &projected,
                ..local
            },
            scope,
            inherited,
            &herds,
            &mut nodes,
            orientation,
        )?;
        let mut container = None;
        if let Some(id) = scope.container {
            let slot = node_slots[&id];
            let fitted = fit(&projected, &node_slots, slot, &nodes)?;
            projected.nodes[slot].width = fitted.width;
            projected.nodes[slot].height = fitted.height;
            herds.complete_fitted(&fitted);
            interiors.insert(id, nodes.clone());
            container = Some(fitted);
        }
        placed.push(PlacedScope { container, nodes });
    }
    Ok(PlacedWorkspace {
        scopes: placed,
        nears: global_nears,
        herd_fences,
        cluster_refinements,
        restored,
    })
}
