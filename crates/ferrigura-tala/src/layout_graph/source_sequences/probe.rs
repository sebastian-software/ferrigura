// SPDX-License-Identifier: MPL-2.0
// Structural oracle checkpoint for the source AddSequences stage.

use serde::{Deserialize, Serialize};

use super::add_sequences;
use crate::fast_hash::FastHashMap;
use crate::go_rand::GoRand;
use crate::layout_graph::StepPaint;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, GraphArena, SequenceEdgeFacts, SequenceId, SequenceView,
    SourceEdgeAbduction, ViewId,
};
use crate::layout_graph::{LayoutGraph, MAX_EDGES, MAX_NODES};
use crate::limits::Cancellation;
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddSequencesRequest {
    seed: i64,
    graph: LayoutGraph,
    node_state: Vec<SourceNode>,
    active_nodes: Vec<usize>,
    edge_facts: FastHashMap<usize, SequenceEdgeFacts>,
    remembered: Vec<Remembered>,
    #[serde(default)]
    check_placement_abductions: bool,
    #[serde(default)]
    clusters: Vec<SourceCluster>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceNode {
    owned: bool,
    position: Option<Point>,
    invisible: bool,
    is_sequence_step: bool,
    is_container: bool,
    step_paint: Option<StepPaint>,
    sequence: Option<usize>,
}

#[derive(Deserialize)]
struct Remembered {
    vessel: usize,
    nodes: Vec<usize>,
    container: Option<usize>,
}

#[derive(Deserialize)]
struct SourceCluster {
    vessel: usize,
    nodes: Vec<usize>,
    abductions: Vec<AbductionCapture>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddSequencesCapture {
    next_draw: String,
    active_nodes: Vec<usize>,
    active_edges: Vec<usize>,
    nodes: Vec<NodeCapture>,
    edges: Vec<[usize; 2]>,
    containers: Vec<(Option<usize>, Vec<usize>)>,
    sequences: Vec<SequenceCapture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    placement_abductions: Option<PlacementAbductionCapture>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlacementAbductionCapture {
    view_edges: Vec<usize>,
    before_restore: PlacementEdgeCapture,
    after_restore: PlacementEdgeCapture,
    reapplied: PlacementEdgeCapture,
    remaining: Vec<AbductionCapture>,
}

#[derive(Serialize)]
struct PlacementEdgeCapture {
    edges: Vec<[usize; 2]>,
    incidence: Vec<Vec<usize>>,
    abductions: Vec<AbductionCapture>,
}

#[derive(Serialize)]
struct NodeCapture {
    id: String,
    dimensions: [f64; 2],
    position: Option<Point>,
    parent: Option<usize>,
    incident: Vec<usize>,
    owned: bool,
    vessel: Option<usize>,
}

#[derive(Serialize)]
struct SequenceCapture {
    vessel: usize,
    nodes: Vec<usize>,
    container: Option<usize>,
    abductions: Vec<AbductionCapture>,
}

#[derive(Deserialize, Serialize)]
struct AbductionCapture {
    edge: usize,
    original: [Option<usize>; 2],
    current: [Option<usize>; 2],
}

impl From<&SourceEdgeAbduction> for AbductionCapture {
    fn from(abduction: &SourceEdgeAbduction) -> Self {
        Self {
            edge: abduction.edge,
            original: [abduction.original_from, abduction.original_to],
            current: [abduction.current_from, abduction.current_to],
        }
    }
}

/// Replays the pinned grouping stage over an ordered source graph snapshot.
///
/// # Errors
/// Rejects inconsistent graph inventories or exhausted grouping work.
pub fn add_sequences_checkpoint(input: AddSequencesRequest) -> Result<AddSequencesCapture, Error> {
    let nodes = input.graph.nodes.len();
    let edges = input.graph.edges.len();
    if nodes > MAX_NODES || edges > MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if input.graph.roots.iter().any(|&node| node >= nodes)
        || input
            .graph
            .edges
            .iter()
            .any(|edge| edge.from >= nodes || edge.to >= nodes)
        || input.graph.nodes.iter().any(|node| {
            node.parent.is_some_and(|node| node >= nodes)
                || node.children.iter().any(|&node| node >= nodes)
                || node.incident_edges.iter().any(|&edge| edge >= edges)
        })
        || input.clusters.iter().any(|cluster| {
            cluster.vessel >= nodes
                || cluster.nodes.iter().any(|&node| node >= nodes)
                || cluster.abductions.iter().any(|abduction| {
                    abduction.edge >= edges
                        || abduction
                            .original
                            .into_iter()
                            .chain(abduction.current)
                            .flatten()
                            .any(|node| node >= nodes)
                })
        })
        || input
            .node_state
            .iter()
            .any(|node| node.sequence.is_some_and(|id| id >= input.remembered.len()))
        || input.edge_facts.keys().any(|&edge| edge >= edges)
    {
        return Err(Error::InvalidGraph);
    }
    let mut random = GoRand::new(input.seed);
    let mut arena = GraphArena::from_layout_graph(input.graph);
    let root = arena.root();
    let node_count = arena.node_state.len();
    if input.node_state.len() != node_count
        || input.active_nodes.iter().any(|&node| node >= node_count)
        || input.remembered.iter().any(|seq| {
            seq.vessel >= node_count
                || seq.nodes.iter().any(|&node| node >= node_count)
                || seq.container.is_some_and(|node| node >= node_count)
        })
    {
        return Err(Error::InvalidGraph);
    }
    for (node, state) in arena.node_state.iter_mut().zip(input.node_state) {
        node.graph = state.owned.then_some(root);
        node.top_left = state.position;
        node.invisible = state.invisible;
        node.is_container = state.is_container;
        node.is_sequence_step = state.is_sequence_step;
        node.step_paint = state.step_paint;
        node.sequence = state.sequence.map(SequenceId);
    }
    for cluster in input.clusters {
        let id = ClusterId(arena.cluster_records.len());
        if arena
            .clusters_mut(root)
            .insert(cluster.vessel, id)
            .is_some()
        {
            return Err(Error::InvalidGraph);
        }
        arena.node_state[cluster.vessel].is_cluster_vessel = true;
        for &member in &cluster.nodes {
            if member == cluster.vessel || arena.node_state[member].cluster.replace(id).is_some() {
                return Err(Error::InvalidGraph);
            }
        }
        arena.cluster_records.push(ClusterView {
            vessel: Some(cluster.vessel),
            nodes: cluster.nodes.into(),
            abductions: cluster
                .abductions
                .into_iter()
                .map(|abduction| SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: abduction.edge,
                    original_from: abduction.original[0],
                    original_to: abduction.original[1],
                    current_from: abduction.current[0],
                    current_to: abduction.current[1],
                })
                .collect(),
            ..ClusterView::default()
        });
    }
    for remembered in input.remembered {
        let record = SequenceId(arena.sequence_records.len());
        arena.sequence_records.push(SequenceView {
            vessel: Some(remembered.vessel),
            nodes: remembered.nodes.into(),
            container: remembered.container,
            owner: Some(root),
            abductions: Default::default(),
        });
        arena.sequences_mut(root).insert(remembered.vessel, record);
    }
    arena.view_mut(root).nodes = input.active_nodes;
    arena.sequence_edge_facts = input.edge_facts;
    add_sequences(&mut arena, root, &mut random, Cancellation::None)?;
    let mut result = capture(&arena, root, random.int63().to_string());
    if input.check_placement_abductions {
        result.placement_abductions = Some(capture_placement_abductions(&mut arena, root));
    }
    Ok(result)
}

fn capture(arena: &GraphArena, root: ViewId, next_draw: String) -> AddSequencesCapture {
    let mut containers: Vec<_> = arena
        .containers(root)
        .iter()
        .map(|(&parent, nodes)| (parent, nodes.clone()))
        .collect();
    containers.sort_by_key(|(parent, _)| *parent);
    let nodes = arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&arena.node_state)
        .map(|(node, state)| NodeCapture {
            id: node.id.to_string(),
            dimensions: [node.width, node.height],
            position: state.top_left,
            parent: node.parent,
            incident: node.incident_edges.clone(),
            owned: state.graph == Some(root),
            vessel: state
                .sequence
                .and_then(|id| arena.sequence_records[id.0].vessel),
        })
        .collect();
    let mut sequences: Vec<_> = arena
        .sequences(root)
        .iter()
        .map(|(&vessel, &id)| {
            let sequence = &arena.sequence_records[id.0];
            SequenceCapture {
                vessel,
                nodes: sequence.nodes.to_vec(),
                container: sequence.container,
                abductions: sequence
                    .abductions
                    .iter()
                    .map(AbductionCapture::from)
                    .collect(),
            }
        })
        .collect();
    sequences.sort_by_key(|sequence| arena.ordered_graph.nodes[sequence.vessel].id);
    AddSequencesCapture {
        next_draw,
        active_nodes: arena.view(root).nodes.clone(),
        active_edges: arena.view(root).edges.clone(),
        nodes,
        edges: arena
            .ordered_graph
            .edges
            .iter()
            .map(|edge| [edge.from, edge.to])
            .collect(),
        containers,
        sequences,
        placement_abductions: None,
    }
}

fn capture_placement_abductions(arena: &mut GraphArena, root: ViewId) -> PlacementAbductionCapture {
    let child_view = arena.new_view();
    arena.copy_entities_from(child_view, root);
    let children = arena
        .containers(root)
        .get(&None)
        .cloned()
        .unwrap_or_default();
    for &node in &children {
        arena.node_state[node].graph = Some(child_view);
    }
    arena.view_mut(child_view).nodes = children;
    let mut abductions = arena.abduct_container_edges(root, None, child_view);
    let before_restore = capture_placement_edges(arena, &abductions);
    let remaining = arena.restore_edge_abductions(root, &mut abductions);
    let after_restore = capture_placement_edges(arena, &abductions);
    arena.apply_edge_abductions(&abductions);
    PlacementAbductionCapture {
        view_edges: arena.view(child_view).edges.clone(),
        before_restore,
        after_restore,
        reapplied: capture_placement_edges(arena, &abductions),
        remaining: remaining.iter().map(AbductionCapture::from).collect(),
    }
}

fn capture_placement_edges(
    arena: &GraphArena,
    abductions: &[SourceEdgeAbduction],
) -> PlacementEdgeCapture {
    PlacementEdgeCapture {
        edges: arena
            .ordered_graph
            .edges
            .iter()
            .map(|edge| [edge.from, edge.to])
            .collect(),
        incidence: arena
            .ordered_graph
            .nodes
            .iter()
            .map(|node| node.incident_edges.clone())
            .collect(),
        abductions: abductions.iter().map(AbductionCapture::from).collect(),
    }
}
