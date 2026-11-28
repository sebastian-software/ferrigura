// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/cluster_discovery.go.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::stage::add_clusters;
use crate::go_rand::GoRand;
use crate::layout_graph::{
    LayoutGraph, MAX_EDGES, MAX_NODES,
    leaf_clusters::Arrangement,
    source_views::{
        ClusterView, GraphArena, SequenceId, SequenceView, SourceEdgeAbduction,
        cluster_discovery::ClusterDiscovery,
    },
};
use crate::limits::{Cancellation, MAX_TOPOLOGY_DEPTH, WorkError, WorkGuard};
use crate::{Edge, Error, Graph, Node, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterDiscoveryRequest {
    nodes: Vec<NodeInput>,
    edges: Vec<EdgeInput>,
    containers: Vec<(Option<usize>, Vec<usize>)>,
    active_nodes: Vec<usize>,
    sequence: Option<SequenceInput>,
    form: Option<FormationInput>,
    run_seed: Option<i64>,
}

#[derive(Deserialize)]
struct NodeInput {
    id: Option<String>,
    dimensions: [f64; 2],
    position: Option<Point>,
    parent: Option<usize>,
    incident: Vec<usize>,
}

#[derive(Deserialize)]
struct EdgeInput {
    endpoints: [usize; 2],
    arrowheads: [String; 2],
    column: bool,
}

#[derive(Deserialize)]
struct SequenceInput {
    vessel: usize,
    nodes: Vec<usize>,
    abductions: Vec<AbductionInput>,
}

#[derive(Deserialize)]
struct AbductionInput {
    edge: usize,
    original: [Option<usize>; 2],
    current: [Option<usize>; 2],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FormationInput {
    members: Vec<usize>,
    vessel_id: i64,
    arrangement: Arrangement,
    padding: f64,
    fixed_size: bool,
}

#[derive(Serialize)]
struct FormationAbduction(usize, [Option<usize>; 2], [Option<usize>; 2]);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FormationCapture {
    active_nodes: Vec<usize>,
    members: Vec<usize>,
    owners: Vec<Option<usize>>,
    incidence: Vec<Vec<usize>>,
    edge_endpoints: Vec<[usize; 2]>,
    neighbors: Vec<Vec<Option<usize>>>,
    abductions: Vec<FormationAbduction>,
    vessel_size: [f64; 2],
    vessel_position: Option<Point>,
    used: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StageCapture {
    active_nodes: Vec<usize>,
    containers: Vec<(Option<usize>, Vec<usize>)>,
    incidence: Vec<Vec<usize>>,
    edge_endpoints: Vec<[usize; 2]>,
    clusters: Vec<StageCluster>,
    next_draw: String,
    used: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StageCluster {
    vessel: usize,
    id: String,
    members: Vec<usize>,
    container: Option<usize>,
    dimensions: [f64; 2],
    position: Option<Point>,
    arrangement: Option<Arrangement>,
    desired_arrangement: Option<Arrangement>,
    padding: f64,
    fixed_size: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    container_order: Vec<usize>,
    ordered_nodes: Vec<usize>,
    rows: Vec<Row>,
    matches: Vec<Vec<bool>>,
    used: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    formation: Option<FormationCapture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<StageCapture>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    node: usize,
    neighbors: Vec<Option<usize>>,
    edges: Vec<usize>,
    signature: [usize; 5],
    arrowheads: [Vec<String>; 2],
    estimate: [f64; 2],
    no_clustering: bool,
    to_table_column: bool,
}

/// Captures the guarded cluster discovery index of an ordered source graph.
///
/// # Errors
/// Returns an error for invalid references, malformed ownership, or exceeded work.
pub fn cluster_discovery_checkpoint(
    input: ClusterDiscoveryRequest,
) -> Result<impl Serialize, Error> {
    let (count, edges) = (input.nodes.len(), input.edges.len());
    if count > MAX_NODES || edges > MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if input.active_nodes.iter().any(|&slot| slot >= count)
        || input.nodes.iter().any(|node| {
            node.parent.is_some_and(|slot| slot >= count)
                || node.incident.iter().any(|&edge| edge >= edges)
        })
        || input
            .edges
            .iter()
            .any(|edge| edge.endpoints.iter().any(|&slot| slot >= count))
        || input.containers.iter().any(|(parent, nodes)| {
            parent.is_some_and(|slot| slot >= count) || nodes.iter().any(|&slot| slot >= count)
        })
        || input.form.as_ref().is_some_and(|form| {
            form.members.len() < 2 || form.members.iter().any(|&member| member >= count)
        })
        || input.sequence.as_ref().is_some_and(|sequence| {
            sequence.vessel >= count
                || sequence.nodes.iter().any(|&slot| slot >= count)
                || sequence.abductions.iter().any(|abduction| {
                    abduction.edge >= edges
                        || abduction
                            .original
                            .into_iter()
                            .chain(abduction.current)
                            .flatten()
                            .any(|slot| slot >= count)
                })
        })
    {
        return Err(Error::InvalidGraph);
    }
    let mut ancestors = HashSet::new();
    for node in 0..count {
        let mut next = Some(node);
        while let Some(slot) = next {
            if !ancestors.insert(slot) {
                return Err(Error::InvalidGraph);
            }
            if ancestors.len() > MAX_TOPOLOGY_DEPTH {
                return Err(Error::WorkLimit);
            }
            next = input.nodes[slot].parent;
        }
        ancestors.clear();
    }
    let measured = Graph {
        direction: None,
        nodes: input
            .nodes
            .iter()
            .enumerate()
            .map(|(slot, node)| Node {
                id: slot.to_string(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: node.dimensions[0],
                height: node.dimensions[1],
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: input
            .edges
            .iter()
            .enumerate()
            .map(|(slot, edge)| Edge {
                id: slot.to_string(),
                source: edge.endpoints[0].to_string(),
                target: edge.endpoints[1].to_string(),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&measured)?);
    let root = arena.root();
    arena.view_mut(root).nodes = input.active_nodes;
    arena.containers_mut(root).clear();
    for (parent, children) in input.containers {
        if let Some(parent) = parent {
            if children
                .iter()
                .any(|&child| input.nodes[child].parent != Some(parent))
            {
                return Err(Error::InvalidGraph);
            }
            arena.node_state[parent].is_container = true;
        }
        arena.containers_mut(root).insert(parent, children);
    }
    for (slot, node) in input.nodes.into_iter().enumerate() {
        let record = &mut arena.ordered_graph.nodes[slot];
        record.id = node.id.map_or(
            i64::try_from(slot + 1).map_err(|_| Error::WorkLimit),
            |id| id.parse().map_err(|_| Error::InvalidGraph),
        )?;
        record.parent = node.parent;
        record.incident_edges = node.incident;
        arena.node_state[slot].top_left = node.position;
    }
    for (slot, edge) in input.edges.into_iter().enumerate() {
        let record = &mut arena.ordered_graph.edges[slot];
        [record.from, record.to] = edge.endpoints;
        arena.edge_arrowheads.insert(slot, edge.arrowheads);
        if edge.column {
            arena
                .sequence_edge_facts
                .entry(slot)
                .or_default()
                .table_column = true;
        }
    }
    if let Some(sequence) = input.sequence {
        arena.sequence_records.push(SequenceView {
            vessel: Some(sequence.vessel),
            nodes: sequence.nodes,
            owner: Some(root),
            abductions: sequence
                .abductions
                .into_iter()
                .map(|record| SourceEdgeAbduction {
                    edge: record.edge,
                    original_from: record.original[0],
                    original_to: record.original[1],
                    current_from: record.current[0],
                    current_to: record.current[1],
                })
                .collect(),
            ..SequenceView::default()
        });
        arena
            .sequences_mut(root)
            .insert(sequence.vessel, SequenceId(0));
    }
    let mut guard = WorkGuard::new(
        Cancellation::None,
        "cluster discovery parity",
        1_000_000_000,
    )
    .map_err(WorkError::into_layout_error)?;
    let order = arena.container_rdfs_order(root, None, || {
        guard.step().map_err(WorkError::into_layout_error)
    })?;
    let mut result = capture(&mut arena, &order, input.form, &mut guard)?;
    if let Some(seed) = input.run_seed {
        result.stage = Some(capture_stage(&mut arena, seed)?);
    }
    Ok(result)
}

fn capture(
    arena: &mut GraphArena,
    order: &[usize],
    form: Option<FormationInput>,
    guard: &mut WorkGuard<'_>,
) -> Result<Capture, Error> {
    let mut index = ClusterDiscovery::build(arena, arena.root(), order, guard)?;
    let sorted = |entries: &HashSet<String>| {
        let mut result: Vec<_> = entries.iter().cloned().collect();
        result.sort_unstable();
        result
    };
    let rows = index
        .ordered_nodes
        .iter()
        .map(|&node| {
            let value = &index.infos[&node];
            let signature = &value.signature;
            Row {
                node,
                neighbors: value.neighbors.clone(),
                edges: value.edges.clone(),
                signature: [
                    signature.from,
                    signature.to,
                    signature.bidirectional,
                    signature.undirected,
                    signature.directed,
                ],
                arrowheads: [
                    sorted(&signature.from_arrowheads),
                    sorted(&signature.to_arrowheads),
                ],
                estimate: [value.estimated_width, value.estimated_height],
                no_clustering: value.no_clustering,
                to_table_column: value.to_table_column,
            }
        })
        .collect();
    let matches = index
        .ordered_nodes
        .iter()
        .map(|node| {
            index
                .ordered_nodes
                .iter()
                .map(|other| {
                    index.infos[node]
                        .signature
                        .matches(&index.infos[other].signature)
                })
                .collect()
        })
        .collect();
    let used = guard.used();
    let formation = form
        .map(|form| capture_formation(arena, &mut index, form, guard))
        .transpose()?;
    Ok(Capture {
        container_order: order.to_vec(),
        ordered_nodes: index.ordered_nodes,
        rows,
        matches,
        used,
        formation,
        stage: None,
    })
}

fn capture_formation(
    arena: &mut GraphArena,
    index: &mut ClusterDiscovery,
    form: FormationInput,
    guard: &mut WorkGuard<'_>,
) -> Result<FormationCapture, Error> {
    let view = arena.root();
    let cluster = arena.install_cluster(
        view,
        form.vessel_id,
        ClusterView {
            nodes: form.members,
            arrangement: Some(form.arrangement),
            desired_arrangement: Some(form.arrangement),
            padding: form.padding,
            fixed_size: form.fixed_size,
            ..ClusterView::default()
        },
    )?;
    let vessel = arena.cluster_records[cluster.0]
        .vessel
        .ok_or(Error::InvalidGraph)?;
    let edges = index.incident_edges(&arena.cluster_records[cluster.0].nodes, guard)?;
    arena.abduct_cluster_edges(cluster, &edges, guard)?;
    index.refresh_after_abduction(arena, view, vessel, &edges, guard)?;
    let record = &arena.cluster_records[cluster.0];
    let body = &arena.ordered_graph.nodes[vessel];
    Ok(FormationCapture {
        active_nodes: arena.view(view).nodes.clone(),
        members: record.nodes.clone(),
        owners: arena
            .node_state
            .iter()
            .map(|node| node.cluster.map(|id| id.0))
            .collect(),
        incidence: arena
            .ordered_graph
            .nodes
            .iter()
            .map(|node| node.incident_edges.clone())
            .collect(),
        edge_endpoints: arena
            .ordered_graph
            .edges
            .iter()
            .map(|edge| [edge.from, edge.to])
            .collect(),
        neighbors: index
            .ordered_nodes
            .iter()
            .map(|node| index.infos[node].neighbors.clone())
            .collect(),
        abductions: record
            .abductions
            .iter()
            .map(|a| {
                FormationAbduction(
                    a.edge,
                    [a.original_from, a.original_to],
                    [a.current_from, a.current_to],
                )
            })
            .collect(),
        vessel_size: [body.width, body.height],
        vessel_position: arena.node_state[vessel].top_left,
        used: guard.used(),
    })
}

fn capture_stage(arena: &mut GraphArena, seed: i64) -> Result<StageCapture, Error> {
    let view = arena.root();
    let mut random = GoRand::new(seed);
    let mut work = WorkGuard::new(Cancellation::None, "AddClustersTransactions", 1_000_000_000)
        .map_err(WorkError::into_layout_error)?;
    // The source probe constructs undecorated rectangles with default
    // container padding. Production callers supply their measured geometry.
    add_clusters(
        arena,
        view,
        seed,
        &mut random,
        Cancellation::None,
        &mut work,
        |_, _, _| [60.0; 4],
    )?;
    let mut containers: Vec<_> = arena
        .containers(view)
        .iter()
        .map(|(&parent, nodes)| (parent, nodes.clone()))
        .collect();
    containers.sort_unstable_by_key(|(parent, _)| *parent);
    let clusters = arena
        .cluster_records
        .iter()
        .map(|record| {
            let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
            let body = &arena.ordered_graph.nodes[vessel];
            Ok(StageCluster {
                vessel,
                id: body.id.to_string(),
                members: record.nodes.clone(),
                container: record.container,
                dimensions: [body.width, body.height],
                position: arena.node_state[vessel].top_left,
                arrangement: record.arrangement,
                desired_arrangement: record.desired_arrangement,
                padding: record.padding,
                fixed_size: record.fixed_size,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(StageCapture {
        active_nodes: arena.view(view).nodes.clone(),
        containers,
        incidence: arena
            .ordered_graph
            .nodes
            .iter()
            .map(|node| node.incident_edges.clone())
            .collect(),
        edge_endpoints: arena
            .ordered_graph
            .edges
            .iter()
            .map(|edge| [edge.from, edge.to])
            .collect(),
        clusters,
        next_draw: random.int63().to_string(),
        used: work.used(),
    })
}
