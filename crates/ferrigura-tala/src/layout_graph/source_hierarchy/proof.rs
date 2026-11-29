// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::super::source_trees::{TreePreprocessInput, preprocess_trees, source_fixture};
use super::super::source_views::{
    ClusterId, ClusterView, GraphArena, HierarchyId, HierarchyView, ViewId,
};
use super::super::{Direction, Label, PackingDecoration};
use super::Discovery;
use super::{candidates, remove_isolated_memberships};
use crate::Error;
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyCandidatesInput {
    graph: TreePreprocessInput,
    #[serde(default)]
    shapes: Vec<(i64, String)>,
    #[serde(default)]
    preprocess_trees: bool,
    #[serde(default)]
    clusters: Vec<(i64, Vec<i64>)>,
    #[serde(default)]
    directions: Vec<(Option<i64>, Option<Direction>)>,
    #[serde(default)]
    memberships: Vec<Vec<(i64, usize)>>,
    #[serde(default)]
    membership_level_counts: Vec<usize>,
    #[serde(default)]
    external_graphs: Vec<Vec<i64>>,
    #[serde(default)]
    without_membership: Vec<i64>,
    #[serde(default)]
    table_columns: Vec<(i64, usize)>,
    #[serde(default)]
    edge_columns: Vec<(i64, [Option<usize>; 2])>,
    #[serde(default)]
    bodies: Vec<(i64, BodyFields)>,
    #[serde(default)]
    edge_labels: Vec<(i64, Label)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BodyFields {
    #[serde(default)]
    padding: [f64; 4],
    #[serde(default)]
    margin: [f64; 4],
    loop_offsets: Option<[f64; 4]>,
    desired_width: Option<f64>,
    desired_height: Option<f64>,
    label: Option<Label>,
    #[serde(default)]
    decoration: PackingDecoration,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyCandidatesCapture {
    candidates: Vec<i64>,
    remaining_memberships: Vec<Vec<(i64, usize)>>,
    member_references: Vec<(i64, usize)>,
}

/// Captures source hierarchy eligibility and isolated-membership cleanup.
/// # Errors
/// Returns an error if the graph or fixture metadata is invalid.
pub fn hierarchy_candidates_checkpoint(
    input: HierarchyCandidatesInput,
) -> Result<HierarchyCandidatesCapture, Error> {
    let mut arena = fixture(input)?;
    let view = arena.root();
    let mut candidates: Vec<_> = candidates(&arena, view)
        .into_iter()
        .map(|slot| arena.ordered_graph.nodes[slot].id)
        .collect();
    candidates.sort_unstable();

    remove_isolated_memberships(&mut arena, view);
    let remaining_memberships = arena
        .hierarchy_records
        .iter()
        .map(|hierarchy| {
            let mut members: Vec<_> = hierarchy
                .levels
                .iter()
                .map(|(&slot, &level)| (arena.ordered_graph.nodes[slot].id, level))
                .collect();
            members.sort_unstable();
            members
        })
        .collect();
    let mut member_references: Vec<_> = arena
        .node_state
        .iter()
        .enumerate()
        .filter_map(|(slot, state)| {
            state
                .hierarchy
                .map(|id| (arena.ordered_graph.nodes[slot].id, id.0))
        })
        .collect();
    member_references.sort_unstable();
    Ok(HierarchyCandidatesCapture {
        candidates,
        remaining_memberships,
        member_references,
    })
}

pub(super) fn fixture(input: HierarchyCandidatesInput) -> Result<GraphArena, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    let slots: HashMap<_, _> = arena
        .ordered_graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    for (id, fields) in input.bodies {
        let slot = *slots.get(&id).ok_or(Error::InvalidGraph)?;
        let node = &mut arena.ordered_graph.nodes[slot];
        let state = &mut arena.node_state[slot];
        state.padding = fields.padding;
        state.margin = fields.margin;
        state.loop_offsets = fields.loop_offsets;
        node.desired_width = fields.desired_width;
        node.desired_height = fields.desired_height;
        node.label = fields.label;
        node.packing_decoration = fields.decoration;
    }
    for (id, label) in input.edge_labels {
        let edge = arena
            .ordered_graph
            .edges
            .iter_mut()
            .find(|edge| edge.id == id)
            .ok_or(Error::InvalidGraph)?;
        edge.label = Some(label);
    }
    for (id, count) in input.table_columns {
        let slot = *slots.get(&id).ok_or(Error::InvalidGraph)?;
        arena.node_state[slot].table_columns = count;
    }
    for (id, columns) in input.edge_columns {
        let slot = arena
            .ordered_graph
            .edges
            .iter()
            .position(|edge| edge.id == id)
            .ok_or(Error::InvalidGraph)?;
        arena.edge_columns.insert(slot, columns);
    }
    for (id, name) in input.shapes {
        let slot = *slots.get(&id).ok_or(Error::InvalidGraph)?;
        arena.node_state[slot].source_shape =
            Some(D2ShapeKind::from_type_name(&name).ok_or(Error::InvalidGraph)?);
    }
    for (vessel, members) in input.clusters {
        let vessel = *slots.get(&vessel).ok_or(Error::InvalidGraph)?;
        let id = ClusterId(arena.cluster_records.len());
        let nodes = members
            .into_iter()
            .map(|member| slots.get(&member).copied().ok_or(Error::InvalidGraph))
            .collect::<Result<Vec<_>, _>>()?;
        for &node in &nodes {
            arena.node_state[node].cluster = Some(id);
        }
        arena.node_state[vessel].is_cluster_vessel = true;
        arena.cluster_records.push(ClusterView {
            vessel: Some(vessel),
            nodes: nodes.into(),
            abductions: Default::default(),
            ..ClusterView::default()
        });
        arena.clusters_mut(view).insert(vessel, id);
    }
    for (container, direction) in input.directions {
        let slot = container
            .map(|id| slots.get(&id).copied().ok_or(Error::InvalidGraph))
            .transpose()?;
        if let Some(direction) = direction {
            arena.directions_mut(view).insert(slot, direction);
        } else {
            arena.record_unset_source_direction(view, slot);
        }
    }
    if input.preprocess_trees {
        preprocess_trees(&mut arena, view, Cancellation::None)?;
    }
    for nodes in input.external_graphs {
        let external = arena.new_view();
        arena.view_mut(external).nodes = nodes
            .into_iter()
            .map(|id| slots.get(&id).copied().ok_or(Error::InvalidGraph))
            .collect::<Result<Vec<_>, _>>()?;
        arena.reset_active_node_owners(external);
    }
    for (index, members) in input.memberships.into_iter().enumerate() {
        let hierarchy = HierarchyId(arena.hierarchy_records.len());
        let mut record = HierarchyView::default();
        for (id, level) in members {
            let slot = *slots.get(&id).ok_or(Error::InvalidGraph)?;
            arena.node_state[slot].hierarchy = Some(hierarchy);
            record.levels.insert(slot, level);
            record.level_count = record.level_count.max(level + 1);
        }
        if let Some(&count) = input.membership_level_counts.get(index) {
            record.level_count = count;
        }
        arena.hierarchy_records.push(record);
    }
    for id in input.without_membership {
        let node = *slots.get(&id).ok_or(Error::InvalidGraph)?;
        arena.node_state[node].hierarchy = None;
    }
    Ok(arena)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyBuildInput {
    scope: HierarchyCandidatesInput,
    force: bool,
    #[serde(default)]
    skip_directed_split_joins: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyBuildCapture {
    levels: Option<Vec<(i64, usize)>>,
    level_count: Option<usize>,
    used_directed_split_join: bool,
}

/// Captures the accepted source rank mapping for a localized component.
/// # Errors
/// Returns an error for malformed topology or exhausted ranking work.
pub fn hierarchy_build_checkpoint(
    input: HierarchyBuildInput,
) -> Result<HierarchyBuildCapture, Error> {
    build_with_cancellation(input, Cancellation::None)
}

pub(super) fn build_with_cancellation(
    input: HierarchyBuildInput,
    cancellation: Cancellation<'_>,
) -> Result<HierarchyBuildCapture, Error> {
    let arena = fixture(input.scope)?;
    let view = arena.root();
    let candidates = candidates(&arena, view);
    let mut discovery = Discovery {
        skip_directed_split_joins: input.skip_directed_split_joins,
        ..Discovery::default()
    };
    let hierarchy = discovery.build(&arena, view, input.force, &candidates, &[], cancellation)?;
    let level_count = hierarchy.as_ref().map(|hierarchy| hierarchy.level_count);
    let levels = hierarchy.map(|hierarchy| {
        let mut levels: Vec<_> = hierarchy
            .levels
            .into_iter()
            .map(|(node, level)| (arena.ordered_graph.nodes[node].id, level))
            .collect();
        levels.sort_unstable();
        levels
    });
    Ok(HierarchyBuildCapture {
        levels,
        level_count,
        used_directed_split_join: discovery.used_directed_split_join,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyAssignInput {
    scope: HierarchyCandidatesInput,
    #[serde(default)]
    skip_directed_split_joins: bool,
}

/// Source topology at each handoff to ranked component placement.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyStageCapture {
    scopes: Vec<RankedScope>,
    restored_edges: Vec<(i64, i64, i64)>,
    restored_nears: Vec<(i64, Vec<i64>)>,
    restored_root_owners: Vec<i64>,
    members: Vec<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RankedScope {
    nodes: Vec<i64>,
    edges: Vec<(i64, i64, i64)>,
    cell_size: f64,
    shared_owners: Vec<i64>,
    nears: Vec<(i64, Vec<i64>)>,
}

/// Observes the topological handoffs in PreprocessHierarchies.
/// # Errors
/// Returns an error if hierarchy discovery or recursive scoping fails.
pub fn hierarchy_stage_checkpoint(
    input: HierarchyAssignInput,
) -> Result<HierarchyStageCapture, Error> {
    use crate::go_rand::GoRand;
    use crate::limits::{WorkError, WorkGuard};
    let mut arena = fixture(input.scope)?;
    let source = arena.root();
    let mut scopes = Vec::new();
    let mut discovery = Discovery {
        skip_directed_split_joins: input.skip_directed_split_joins,
        ..Discovery::default()
    };
    let mut random = GoRand::new(3);
    let mut work = WorkGuard::new(Cancellation::None, "AutolayoutTransactions", 1_000_000_000)
        .map_err(WorkError::into_layout_error)?;
    super::stage::preprocess(
        &mut arena,
        source,
        &mut discovery,
        &mut random,
        Cancellation::None,
        &mut work,
        |arena, view, _, _, _| {
            let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
            scopes.push(RankedScope {
                nodes: arena.view(view).nodes.iter().copied().map(id).collect(),
                edges: ranked_edges(arena, view),
                cell_size: arena.view(view).cell_size,
                shared_owners: ranked_owners(arena, source, view),
                nears: ranked_nears(arena, source),
            });
            Ok(())
        },
    )?;
    let members = arena
        .view(source)
        .nodes
        .iter()
        .copied()
        .filter(|&slot| arena.node_state[slot].hierarchy.is_some())
        .map(|slot| arena.ordered_graph.nodes[slot].id)
        .collect();
    Ok(HierarchyStageCapture {
        scopes,
        restored_edges: ranked_edges(&arena, source),
        restored_nears: ranked_nears(&arena, source),
        restored_root_owners: ranked_owners(&arena, source, source),
        members,
    })
}

fn ranked_owners(arena: &GraphArena, source: ViewId, owner: ViewId) -> Vec<i64> {
    arena
        .view(source)
        .nodes
        .iter()
        .copied()
        .filter(|&slot| arena.node_state[slot].graph == Some(owner))
        .map(|slot| arena.ordered_graph.nodes[slot].id)
        .collect()
}

fn ranked_nears(arena: &GraphArena, source: ViewId) -> Vec<(i64, Vec<i64>)> {
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    arena
        .view(source)
        .nodes
        .iter()
        .copied()
        .filter(|&slot| !arena.node_state[slot].nears.is_empty())
        .map(|slot| {
            let mut neighbors: Vec<_> = arena.node_state[slot]
                .nears
                .iter()
                .copied()
                .map(id)
                .collect();
            neighbors.sort_unstable();
            (id(slot), neighbors)
        })
        .collect()
}

fn ranked_edges(arena: &GraphArena, view: ViewId) -> Vec<(i64, i64, i64)> {
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    arena
        .view(view)
        .edges
        .iter()
        .map(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            (edge.id, id(edge.from), id(edge.to))
        })
        .collect()
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyAssignCapture {
    nodes: Vec<i64>,
    edges: Vec<(i64, i64, i64)>,
    node_records: Vec<AssignedNode>,
    memberships: Vec<AssignedHierarchy>,
    prior_levels: Vec<Vec<(i64, usize)>>,
    used_directed_split_join: bool,
}

#[derive(Debug, PartialEq, Serialize)]
struct AssignedNode {
    node: i64,
    graph: Option<usize>,
    incident: Vec<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct AssignedHierarchy {
    members: Vec<i64>,
    levels: Vec<(i64, usize)>,
    level_count: usize,
}

/// Captures assigned source levels, shared memberships and restored topology.
/// # Errors
/// Returns an error if assignment cannot complete on the given graph.
pub fn hierarchy_assign_checkpoint(
    input: HierarchyAssignInput,
) -> Result<HierarchyAssignCapture, Error> {
    let mut arena = fixture(input.scope)?;
    let view = arena.root();
    let old_records = arena.hierarchy_records.len();
    let owners: Vec<_> = arena.node_state.iter().map(|node| node.graph).collect();
    let candidates = candidates(&arena, view);
    let mut discovery = Discovery {
        skip_directed_split_joins: input.skip_directed_split_joins,
        ..Discovery::default()
    };
    discovery.assign(&mut arena, view, None, &candidates, Cancellation::None)?;

    let node_id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    let edge_id = |slot: usize| arena.ordered_graph.edges[slot].id;
    let levels = |hierarchy: &HierarchyView| {
        let mut levels: Vec<_> = hierarchy
            .levels
            .iter()
            .map(|(&node, &level)| (node_id(node), level))
            .collect();
        levels.sort_unstable();
        levels
    };
    let mut owner_ids = vec![view];
    for owner in owners.into_iter().flatten() {
        if !owner_ids.contains(&owner) {
            owner_ids.push(owner);
        }
    }
    let mut node_records: Vec<_> = arena
        .ordered_graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| AssignedNode {
            node: node.id,
            graph: arena.node_state[slot].graph.map(|owner| {
                owner_ids
                    .iter()
                    .position(|&value| value == owner)
                    .unwrap_or(usize::MAX)
            }),
            incident: node.incident_edges.iter().copied().map(edge_id).collect(),
        })
        .collect();
    node_records.sort_by_key(|node| node.node);
    let mut groups = HashMap::<HierarchyId, Vec<i64>>::new();
    for (slot, node) in arena.node_state.iter().enumerate() {
        if let Some(id) = node.hierarchy {
            groups.entry(id).or_default().push(node_id(slot));
        }
    }
    let mut memberships = Vec::new();
    for (id, mut members) in groups {
        let hierarchy = &arena.hierarchy_records[id.0];
        members.sort_unstable();
        memberships.push(AssignedHierarchy {
            members,
            levels: levels(hierarchy),
            level_count: hierarchy.level_count,
        });
    }
    memberships.sort_by(|left, right| left.members.cmp(&right.members));
    Ok(HierarchyAssignCapture {
        nodes: arena
            .view(view)
            .nodes
            .iter()
            .copied()
            .map(node_id)
            .collect(),
        edges: arena
            .view(view)
            .edges
            .iter()
            .map(|&slot| {
                let edge = &arena.ordered_graph.edges[slot];
                (edge.id, node_id(edge.from), node_id(edge.to))
            })
            .collect(),
        node_records,
        memberships,
        prior_levels: arena
            .hierarchy_records
            .iter()
            .take(old_records)
            .map(levels)
            .collect(),
        used_directed_split_join: discovery.used_directed_split_join,
    })
}
