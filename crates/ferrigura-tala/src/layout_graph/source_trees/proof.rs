// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::super::source_views::{GraphArena, SequenceId, SequenceView, TreeId, ViewId};
use super::super::{LayoutEdge, LayoutGraph, LayoutNode, Shape};
use super::{Preprocessing, preprocess_trees_guarded};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};
use crate::{Error, Point};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreePreprocessInput {
    nodes: Vec<NodeInput>,
    edges: Vec<EdgeInput>,
    containers: Vec<(Option<i64>, Vec<i64>)>,
    sequences: Vec<(i64, Vec<i64>)>,
    root_hierarchy: bool,
    pub(super) extract_only: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeInput {
    id: i64,
    parent: Option<i64>,
    fixed: bool,
    fixed_point: Option<Point>,
    top_left: Option<Point>,
    width: Option<f64>,
    height: Option<f64>,
    table: bool,
    is_container: bool,
    force_hierarchy: bool,
    nears: Vec<i64>,
    active: bool,
    owns_graph: bool,
}

#[derive(Clone, Deserialize)]
struct EdgeInput {
    id: i64,
    from: i64,
    to: i64,
    arrows: [String; 2],
    #[serde(default)]
    route: Vec<Point>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreePreprocessCapture {
    nodes: Vec<i64>,
    edges: Vec<i64>,
    containers: Vec<(Option<i64>, Vec<i64>)>,
    forest: Vec<(i64, Vec<TreeRecord>)>,
    node_to_tree: Option<Vec<i64>>,
    node_records: Vec<NodeRecord>,
    work: i64,
}

#[derive(Debug, PartialEq, Serialize)]
struct TreeRecord {
    node: i64,
    parent: Option<i64>,
    children: Vec<i64>,
    edge: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeRecord {
    node: i64,
    parent: Option<i64>,
    owns_graph: bool,
    incident: Vec<i64>,
}

pub(crate) fn fixture(input: &TreePreprocessInput) -> Result<GraphArena, Error> {
    let slots: HashMap<_, _> = input
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let slot = |id| slots.get(&id).copied().ok_or(Error::InvalidGraph);
    let mut nodes = Vec::new();
    for (index, node) in input.nodes.iter().enumerate() {
        nodes.push(LayoutNode {
            id: node.id,
            input_index: index,
            absolute_id: node.id.to_string(),
            parent: node.parent.map(slot).transpose()?,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: if node.table {
                Shape::Table
            } else {
                Shape::Square
            },
            width: node.width.unwrap_or(100.0),
            height: node.height.unwrap_or(100.0),
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: node
                .fixed
                .then(|| node.fixed_point.unwrap_or(Point { x: 0.0, y: 0.0 })),
            packing_decoration: Default::default(),
        });
    }
    let mut edges = Vec::new();
    let arrow_exists = |arrow: &str| !matches!(arrow, "" | "none");
    for edge in &input.edges {
        let (from, to) = (slot(edge.from)?, slot(edge.to)?);
        nodes[from].incident_edges.push(edges.len());
        if from != to {
            nodes[to].incident_edges.push(edges.len());
        }
        edges.push(LayoutEdge {
            id: edge.id,
            absolute_id: edge.id.to_string(),
            from,
            to,
            source_arrow: arrow_exists(&edge.arrows[0]),
            target_arrow: arrow_exists(&edge.arrows[1]),
            reversed_for_layout: false,
            min_width: 0.0,
            min_height: 0.0,
            label: None,
            is_curve: false,
            border_radius: None,
        });
    }
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes,
        edges,
    });
    let view = arena.root();
    arena.view_mut(view).nodes = input
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(slot, node)| node.active.then_some(slot))
        .collect();
    arena.view_mut(view).is_root_hierarchy = input.root_hierarchy;
    for (index, node) in input.nodes.iter().enumerate() {
        let state = &mut arena.node_state[index];
        state.graph = node.owns_graph.then_some(view);
        state.top_left = node.top_left;
        state.is_container = node.is_container;
        state.force_hierarchy = node.force_hierarchy;
        for &near in &node.nears {
            state.nears.insert(slot(near)?);
        }
    }
    for (container, nodes) in &input.containers {
        let container = container.map(slot).transpose()?;
        let nodes = nodes
            .iter()
            .copied()
            .map(slot)
            .collect::<Result<Vec<_>, _>>()?;
        arena.containers_mut(view).insert(container, nodes);
    }
    for (vessel, members) in &input.sequences {
        let vessel = slot(*vessel)?;
        let nodes = members
            .iter()
            .copied()
            .map(slot)
            .collect::<Result<Vec<_>, _>>()?;
        let id = SequenceId(arena.sequence_records.len());
        for &node in &nodes {
            arena.node_state[node].sequence = Some(id);
        }
        arena.sequence_records.push(SequenceView {
            vessel: Some(vessel),
            nodes: nodes.into(),
            container: arena.ordered_graph.nodes[vessel].parent,
            owner: Some(view),
            abductions: Default::default(),
        });
        arena.sequences_mut(view).insert(vessel, id);
    }
    arena.edge_arrowheads = input
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (slot, edge.arrows.clone()))
        .collect();
    for (slot, edge) in input.edges.iter().enumerate() {
        if !edge.route.is_empty() {
            arena.edge_routes.insert(slot, edge.route.clone());
        }
    }
    Ok(arena)
}

/// Captures the raw tree extraction or the complete guarded tree stage on an
/// already validated, isolated debug fixture.
/// # Errors
/// Returns an error if the fixture or resulting topology is invalid.
pub fn tree_preprocess_checkpoint(
    input: TreePreprocessInput,
) -> Result<TreePreprocessCapture, Error> {
    let mut arena = fixture(&input)?;
    let view = arena.root();
    let mut work = WorkGuard::new(Cancellation::None, "PreprocessTrees", MAX_ENGINE_WORK_UNITS)
        .map_err(WorkError::into_layout_error)?;
    if input.extract_only {
        let roots = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut work,
        }
        .extract_trees()?;
        arena.replace_trees(view, roots);
    } else {
        preprocess_trees_guarded(&mut arena, view, &mut work)?;
    }
    Ok(capture(&arena, view, work.used()))
}

pub(super) fn capture(arena: &GraphArena, view: ViewId, work: i64) -> TreePreprocessCapture {
    let node_id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    let edge_id = |slot: usize| arena.ordered_graph.edges[slot].id;
    let tree_node_id = |tree: TreeId| node_id(arena.tree_records[tree.0].node);

    let mut containers: Vec<_> = arena
        .containers(view)
        .iter()
        .map(|(parent, nodes)| {
            (
                parent.map(node_id),
                nodes.iter().copied().map(node_id).collect(),
            )
        })
        .collect();
    containers.sort_by_key(|(container, _)| *container);

    let mut forest = Vec::new();
    for (&sentinel, roots) in arena.trees(view) {
        let sentinel = sentinel.expect("extraction only registers real node sentinels");
        let mut records = Vec::new();
        let mut stack: Vec<_> = roots.iter().copied().rev().collect();
        while let Some(tree) = stack.pop() {
            let record = &arena.tree_records[tree.0];
            records.push(TreeRecord {
                node: node_id(record.node),
                parent: record.parent.map(tree_node_id),
                children: record.children.iter().copied().map(tree_node_id).collect(),
                edge: record.sentinel_edge.map(edge_id),
            });
            stack.extend(record.children.iter().copied().rev());
        }
        forest.push((node_id(sentinel), records));
    }
    forest.sort_by_key(|(sentinel, _)| *sentinel);

    let node_to_tree = arena.node_to_tree(view).map(|index| {
        let mut ids: Vec<_> = index.keys().copied().map(node_id).collect();
        ids.sort_unstable();
        ids
    });
    TreePreprocessCapture {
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
            .copied()
            .map(edge_id)
            .collect(),
        containers,
        forest,
        node_to_tree,
        node_records: arena
            .ordered_graph
            .nodes
            .iter()
            .enumerate()
            .map(|(slot, node)| NodeRecord {
                node: node.id,
                parent: node.parent.map(node_id),
                owns_graph: arena.node_state[slot].graph == Some(view),
                incident: node.incident_edges.iter().copied().map(edge_id).collect(),
            })
            .collect(),
        work,
    }
}
