// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placement/node_placement.go.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;

use super::fitting::{fit, position_children};
use super::orientation::{OrientationTrial, direct_compound_component, orient_source_interior};
use super::trees::{RestoredScope, ScopeTrees};
use super::{
    FittedContainer, Herds, MAX_NEAR_WORK, NodeNears, PlacedBody, Scope, ScopePlan, Visit,
};
use crate::layout_graph::{Component, LayoutGraph, reachability};
use crate::sizeless::measured::MeasuredComponent;
use crate::sizeless::{
    ClusterLink, ClusterRefinement, HerdFence, ScopedCosts, optimize_local_clusters,
};
use crate::sizeless::{
    FrameAbduction, FrameDescendant, FrameScoring, RelativeBody, combine_flat_components,
    direct_flat_component_for_trial, optimize_scoped_bodies,
};
use crate::{Error, Graph, Point};

#[derive(Serialize)]
pub(in crate::layout_graph) struct PlacedLeaf {
    #[serde(flatten)]
    frame: FittedContainer,
    nodes: Vec<PlacedBody>,
}

pub(in crate::layout_graph) fn place_all(
    input: &Graph,
    graph: &LayoutGraph,
    seed: i64,
    positioned_frames: &[PlacedBody],
) -> Result<Vec<PlacedLeaf>, Error> {
    if graph.nodes.len() <= 1 || graph.edges.iter().any(|edge| edge.from == edge.to) {
        return Err(Error::UnsupportedGraph);
    }
    let topology = graph.tree_preprocess()?;
    let plan = ScopePlan::for_topology(graph, &topology, false)?;
    let node_slots = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let edge_slots = graph
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (edge.id, slot))
        .collect();
    let mut near_work = MAX_NEAR_WORK;
    let common_uncles =
        super::common_uncle::common_uncle_siblings(graph, &topology, &mut near_work)?;
    let state = LocalInputs {
        input,
        graph,
        authored: graph,
        node_slots: &node_slots,
        edge_slots: &edge_slots,
        interiors: &HashMap::new(),
        common_uncles: &common_uncles,
        clusters: ScopedClusters::default(),
        trees: None,
    };
    let mut positioned: HashMap<_, _> = positioned_frames
        .iter()
        .map(|body| (body.id, body))
        .collect();
    if positioned.len() != positioned_frames.len() {
        return Err(Error::InvalidGraph);
    }
    let mut herds = Herds::new(graph, &node_slots, &[])?;
    let mut placed = Vec::new();
    for visit in plan.visits() {
        let Visit::Place { slot, parent } = visit else {
            continue;
        };
        let scope = &plan.scopes[slot];
        let Some(container) = scope.container else {
            continue;
        };
        if scope
            .nodes
            .iter()
            .any(|id| plan.scope_slots.contains_key(&Some(*id)))
        {
            continue;
        }
        let index = node_slots[&container];
        let inherited = plan.inherited(parent);
        let nears = super::assign_nears(graph, &node_slots, scope, inherited, &mut near_work)?;
        herds.assign(scope, inherited, &mut near_work)?;
        let mut orientation = OrientationTrial::default();
        let mut nodes =
            place_children(&state, scope, &nears, &herds, seed, &mut orientation)?.bodies;
        orient_source_interior(
            &state,
            scope,
            inherited,
            &herds,
            &mut nodes,
            &mut orientation,
        )?;
        let frame = fit(graph, &node_slots, index, &nodes)?;
        herds.complete_fitted(&frame);
        if let Some(body) = positioned.remove(&container) {
            if (body.width, body.height) != (frame.width, frame.height) {
                return Err(Error::InvalidGraph);
            }
            position_children(graph, &node_slots, body, &mut nodes)?;
        }
        placed.push(PlacedLeaf { frame, nodes });
    }
    if !positioned.is_empty() {
        return Err(Error::InvalidGraph);
    }
    Ok(placed)
}

#[derive(Clone, Copy)]
pub(super) struct LocalInputs<'a> {
    pub input: &'a Graph,
    pub graph: &'a LayoutGraph,
    pub authored: &'a LayoutGraph,
    pub node_slots: &'a HashMap<i64, usize>,
    pub edge_slots: &'a HashMap<i64, usize>,
    pub interiors: &'a HashMap<i64, Vec<PlacedBody>>,
    pub common_uncles: &'a [Option<Arc<[usize]>>],
    pub clusters: ScopedClusters<'a>,
    pub trees: Option<&'a ScopeTrees<'a>>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct ScopedClusters<'a> {
    pub links: &'a [Option<ClusterLink>],
    pub refinements: &'a [ClusterRefinement],
}

pub(super) struct ScopedChildren {
    pub bodies: Vec<PlacedBody>,
    pub fences: Vec<(i64, Option<HerdFence>)>,
    pub mirrored: HashMap<i64, Vec<PlacedBody>>,
    pub mirrored_descendants: HashMap<i64, (bool, bool)>,
    pub clusters: Vec<ClusterRefinement>,
    pub restored: RestoredScope,
}

pub(super) fn place_children(
    state: &LocalInputs<'_>,
    scope: &Scope,
    hints: &[NodeNears],
    herds: &Herds<'_>,
    seed: i64,
    orientation: &mut OrientationTrial,
) -> Result<ScopedChildren, Error> {
    let mut siblings: Vec<_> = scope.nodes.iter().map(|id| state.node_slots[id]).collect();
    let direction = scope.container.map_or(state.graph.direction, |id| {
        state.graph.nodes[state.node_slots[&id]].direction
    });
    let components = split_components(scope, hints, state);
    let find_nears: HashMap<_, _> = hints.iter().map(|hint| (hint.id, &hint.nears)).collect();
    let mut boxes = Vec::with_capacity(components.len());
    let mut numeric_ids = Vec::with_capacity(scope.nodes.len());
    let mut fences = Vec::with_capacity(scope.nodes.len());
    let mut mirrored = HashMap::new();
    let mut mirrored_descendants = HashMap::new();
    let mut clusters = Vec::new();
    let mut restored = RestoredScope::default();
    let mut restored_edge_slots = Vec::new();
    for component in &components {
        let mut part = MeasuredComponent::project_scope(
            state.input,
            state.graph,
            component,
            &siblings,
            direction,
        );
        let local: HashMap<_, _> = part.node_ids.iter().copied().zip(0..).collect();
        let nears: Vec<_> = part
            .node_ids
            .iter()
            .map(|id| find_nears[id].iter().map(|near| local[near]).collect())
            .collect();
        let herd_sides: Vec<_> = part.node_ids.iter().map(|&id| herds.side(id)).collect();
        let framed = part
            .node_ids
            .iter()
            .any(|id| state.interiors.contains_key(id));
        let geometry = framed
            .then(|| frame_geometry(state, scope, &part, &local))
            .transpose()?;
        let frames = geometry
            .as_ref()
            .map(|(descendants, abductions)| FrameScoring {
                ids: &part.node_ids,
                abductions,
                descendants,
            });
        let common_uncles = part
            .node_ids
            .iter()
            .map(|id| match &state.common_uncles[state.node_slots[id]] {
                None => Ok(Vec::new()),
                Some(siblings) => siblings
                    .iter()
                    .map(|&sibling| {
                        local
                            .get(&state.authored.nodes[sibling].id)
                            .copied()
                            .ok_or(Error::UnsupportedGraph)
                    })
                    .collect(),
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let project_link = |index: usize| {
            let mut link = state.clusters.links.get(index).copied().flatten()?;
            let projected = |slot: usize| local.get(&state.graph.nodes[slot].id).copied();
            link.vessel = projected(link.vessel)?;
            link.other_external = link.other_external.and_then(projected);
            Some(link)
        };
        let mut cluster_links = if state.clusters.links.is_empty() {
            Vec::new()
        } else {
            component
                .edges
                .iter()
                .map(|&edge| project_link(edge))
                .collect()
        };
        let mut placed = optimize_scoped_bodies(
            &part.graph,
            seed,
            part.order(),
            &nears,
            &herd_sides,
            ScopedCosts {
                frames,
                common_uncles,
                clusters: &cluster_links,
                scoped_container: scope.container.is_some(),
            },
        )?;
        let mut local_clusters = state
            .clusters
            .refinements
            .iter()
            .filter_map(|cluster| {
                let vessel = local.get(&state.graph.nodes[cluster.vessel].id).copied()?;
                let mut cluster = cluster.clone();
                cluster.vessel = vessel;
                cluster.external = cluster
                    .external
                    .iter()
                    .filter_map(|&external| local.get(&state.graph.nodes[external].id).copied())
                    .collect();
                Some(cluster)
            })
            .collect::<Vec<_>>();
        if !local_clusters.is_empty() {
            optimize_local_clusters(
                &part.graph,
                &mut placed.nodes,
                part.order(),
                &mut local_clusters,
                &mut cluster_links,
            )?;
        }
        fences.extend(part.node_ids.iter().copied().zip(placed.fences));
        let original_tree_count = restored.owner_order.len();
        if let Some(trees) = state.trees
            && let Some(attached) = trees.restore(
                scope.container,
                &part.node_ids,
                component
                    .edges
                    .iter()
                    .map(|&edge| state.graph.edges[edge].id),
                &placed.nodes,
            )?
        {
            let mut expanded = Component {
                nodes: component.nodes.clone(),
                edges: component.edges.clone(),
            };
            let member_slots = attached
                .ordered_members
                .iter()
                .map(|&node| state.node_slots[&trees.node_id(node)]);
            let edge_slots = attached
                .ordered_edges
                .iter()
                .map(|&edge| state.edge_slots[&trees.edge_id(edge)]);
            siblings.extend(member_slots.clone());
            expanded.nodes.extend(member_slots);
            restored_edge_slots.extend(edge_slots.clone());
            expanded.edges.extend(edge_slots);
            part = MeasuredComponent::project_scope(
                state.input,
                state.graph,
                &expanded,
                &siblings,
                direction,
            );
            // The owning graph has taken back the tree members by the time
            // Direct counts edges incident to the local graph's children.
            (part.graph.edges, part.edge_owners) = std::mem::take(&mut part.graph.edges)
                .into_iter()
                .zip(std::mem::take(&mut part.edge_owners))
                .filter(|(_, owners)| owners.iter().any(|&node| node < component.nodes.len()))
                .unzip();
            placed.nodes = attached.bodies;
            restored.members.extend(attached.ordered_members);
            restored.edges.extend(attached.ordered_edges);
            restored.owner_order.extend(attached.owner_order);
        }
        let global_slot = |local: usize| state.node_slots[&part.node_ids[local]];
        let axes = if let Some((descendants, _)) = &geometry {
            let directed = direct_compound_component(
                state,
                scope,
                &part,
                &mut placed.nodes,
                descendants,
                orientation,
            )?;
            mirrored.extend(directed.contents);
            mirrored_descendants.extend(
                directed
                    .mirrored_nodes
                    .into_iter()
                    .map(|id| (id, directed.axes)),
            );
            directed.axes
        } else {
            direct_flat_component_for_trial(&part.graph, &mut placed.nodes, orientation)?
        };
        for attachment in &mut restored.owner_order[original_tree_count..] {
            attachment.mirror(axes);
        }
        for mut cluster in local_clusters {
            cluster.mirror_members(&placed.nodes[cluster.vessel], axes);
            cluster.vessel = global_slot(cluster.vessel);
            for external in &mut cluster.external {
                *external = global_slot(*external);
            }
            clusters.push(cluster);
        }
        numeric_ids.extend(part.node_ids);
        boxes.push(placed.nodes);
    }
    let full = Component {
        nodes: siblings.clone(),
        edges: scope
            .edges
            .iter()
            .map(|edge| state.edge_slots[&edge.id])
            .chain(restored_edge_slots)
            .collect(),
    };
    let master =
        MeasuredComponent::project_scope(state.input, state.graph, &full, &siblings, direction);
    combine_flat_components(&master.graph, &mut boxes)?;
    let bodies = boxes
        .into_iter()
        .flatten()
        .zip(numeric_ids)
        .map(|(body, id)| PlacedBody {
            id,
            position: Point {
                x: body.x,
                y: body.y,
            },
            width: body.width,
            height: body.height,
        })
        .collect();
    Ok(ScopedChildren {
        bodies,
        fences,
        mirrored,
        mirrored_descendants,
        clusters,
        restored,
    })
}

fn frame_geometry(
    state: &LocalInputs<'_>,
    scope: &Scope,
    part: &MeasuredComponent,
    local: &HashMap<i64, usize>,
) -> Result<(Vec<FrameDescendant>, Vec<FrameAbduction>), Error> {
    let mut relative = HashMap::new();
    for (owner, &id) in part.node_ids.iter().enumerate() {
        if let Some(interior) = state.interiors.get(&id) {
            let mut nodes = interior.clone();
            let frame = &state.graph.nodes[state.node_slots[&id]];
            let positioned = PlacedBody {
                id,
                position: Point { x: 0.0, y: 0.0 },
                width: frame.width,
                height: frame.height,
            };
            position_children(state.graph, state.node_slots, &positioned, &mut nodes)?;
            for node in nodes {
                relative.insert(
                    node.id,
                    (
                        owner,
                        RelativeBody {
                            id: node.id,
                            position: node.position,
                            width: node.width,
                            height: node.height,
                        },
                    ),
                );
            }
        }
    }
    let mut descendants = Vec::with_capacity(relative.len());
    for (slot, node) in state.authored.nodes.iter().enumerate() {
        let Some(&(owner, body)) = relative.get(&node.id) else {
            continue;
        };
        let parent = node
            .parent
            .map(|parent| state.authored.nodes[parent].id)
            .ok_or(Error::InvalidGraph)?;
        let mut neighbors = Vec::new();
        for &edge in &node.incident_edges {
            let edge = &state.authored.edges[edge];
            let peer = if edge.from == slot {
                edge.to
            } else {
                edge.from
            };
            let id = state.authored.nodes[peer].id;
            if relative
                .get(&id)
                .is_some_and(|(related, _)| *related == owner)
            {
                neighbors.push(id);
            }
        }
        descendants.push(FrameDescendant {
            owner,
            parent,
            body,
            neighbors,
        });
    }
    let mut abductions = Vec::new();
    for edge in &scope.abductions {
        let (Some(from), Some(to)) = (edge.current_from, edge.current_to) else {
            continue;
        };
        let (Some(&from), Some(&to)) = (local.get(&from), local.get(&to)) else {
            continue;
        };
        let resolve = |node: Option<i64>| {
            node.map(|id| {
                relative
                    .get(&id)
                    .map(|(_, body)| *body)
                    .ok_or(Error::InvalidGraph)
            })
            .transpose()
        };
        abductions.push(FrameAbduction {
            from,
            to,
            original_from: resolve(edge.original_from)?,
            original_to: resolve(edge.original_to)?,
        });
    }
    Ok((descendants, abductions))
}

fn split_components(scope: &Scope, hints: &[NodeNears], state: &LocalInputs<'_>) -> Vec<Component> {
    let mut adjacency: HashMap<_, Vec<_>> =
        scope.nodes.iter().map(|&id| (id, Vec::new())).collect();
    for edge in &scope.edges {
        adjacency
            .get_mut(&edge.from)
            .expect("scope owns source")
            .push(edge.to);
        if edge.from != edge.to {
            adjacency
                .get_mut(&edge.to)
                .expect("scope owns target")
                .push(edge.from);
        }
    }
    for hint in hints {
        adjacency
            .get_mut(&hint.id)
            .expect("scope owns near")
            .extend(&hint.nears);
    }
    reachability::split(
        scope.nodes.iter().copied(),
        scope
            .edges
            .iter()
            .map(|edge| (state.edge_slots[&edge.id], edge.from, edge.to)),
        |node| adjacency[&node].iter().copied(),
    )
    .into_iter()
    .map(|group| Component {
        nodes: group
            .nodes
            .into_iter()
            .map(|id| state.node_slots[&id])
            .collect(),
        edges: group.edges,
    })
    .collect()
}
