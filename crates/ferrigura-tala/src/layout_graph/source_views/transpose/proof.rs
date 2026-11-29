// SPDX-License-Identifier: MPL-2.0
// Live-Go observations of source Transpose selection and quarter turns.

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{GraphArena, SourceEdgeAbduction, TransposePlan, TransposeRequest, ViewId};
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, CombineSubgraphScenario, HierarchyId, TreeId,
};
use crate::layout_graph::{Direction, leaf_clusters::Arrangement};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransposeScenario {
    graph: CombineSubgraphScenario,
    pivot: usize,
    cell_size: f64,
    cancel_at: Option<usize>,
    abductions: Option<Vec<[Option<usize>; 4]>>,
    hierarchy: Option<usize>,
    sentinel: Option<usize>,
    tree_member: Option<usize>,
    rotate: Option<Rotation>,
    #[serde(default)]
    all: bool,
    limit: Option<i64>,
    #[serde(default)]
    horizontal: bool,
    cluster: Option<Cluster>,
}

#[derive(Deserialize)]
struct Cluster {
    vessel: usize,
    members: Vec<usize>,
}
#[derive(Deserialize)]
struct Rotation {
    node: usize,
    anchor: usize,
    turns: usize,
    snap: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    center: Option<usize>,
    nodes: Vec<usize>,
    reachability_work: Option<i64>,
    polls: usize,
    positions: Vec<Option<[String; 2]>>,
}

pub fn transpose_checkpoints(
    scenarios: Vec<TransposeScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        scenarios
            .iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

impl TransposeScenario {
    fn arena(&self) -> Result<(GraphArena, ViewId), Error> {
        let (mut arena, _) = self.graph.arena()?;
        let view = arena.root();
        arena.view_mut(view).cell_size = self.cell_size;
        if self.horizontal {
            arena.directions_mut(view).insert(None, Direction::Right);
        }
        if let Some(slot) = self.hierarchy {
            arena.node_state[slot].hierarchy = Some(HierarchyId(0));
        }
        if let Some(slot) = self.sentinel {
            arena.trees_mut(view).insert(Some(slot), Vec::new());
        }
        if let Some(slot) = self.tree_member {
            arena.replace_node_to_tree(view, [(slot, TreeId(0))].into());
        }
        if let Some(cluster) = &self.cluster {
            let id = ClusterId(arena.cluster_records.len());
            arena.cluster_records.push(ClusterView {
                owner: Some(view),
                vessel: Some(cluster.vessel),
                nodes: cluster.members.clone(),
                arrangement: Some(Arrangement::Column),
                desired_arrangement: Some(Arrangement::Column),
                padding: 120.0,
                ..Default::default()
            });
            arena.node_state[cluster.vessel].is_cluster_vessel = true;
            for &member in &cluster.members {
                arena.node_state[member].cluster = Some(id);
            }
            arena.clusters_mut(view).insert(cluster.vessel, id);
            arena
                .view_mut(view)
                .nodes
                .retain(|node| !cluster.members.contains(node));
            if let Some(children) = arena.containers_mut(view).get_mut(&None) {
                children.retain(|slot| !cluster.members.contains(slot));
            }
            let edges = arena.view(view).edges.clone();
            let mut work = WorkGuard::new(Cancellation::None, "TransposeFixture", i64::MAX)
                .map_err(WorkError::into_layout_error)?;
            arena.abduct_cluster_edges(id, &edges, &mut work)?;
        }
        Ok((arena, view))
    }

    fn abductions(&self) -> Option<Vec<SourceEdgeAbduction>> {
        self.abductions.as_ref().map(|edges| {
            edges
                .iter()
                .enumerate()
                .map(
                    |(edge, &[original_from, original_to, current_from, current_to])| {
                        SourceEdgeAbduction {
                            edge,
                            original_from,
                            original_to,
                            current_from,
                            current_to,
                        }
                    },
                )
                .collect()
        })
    }
}

fn observe(scenario: &TransposeScenario) -> Result<Observation, Error> {
    let (mut arena, view) = scenario.arena()?;
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        scenario
            .cancel_at
            .filter(|&at| current >= at)
            .map(|_| CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let abductions = scenario.abductions();
    let mut reachability_work = None;
    let plan = if let Some(rotate) = &scenario.rotate {
        arena.rotate_around(view, rotate.node, rotate.anchor, rotate.turns, rotate.snap)?;
        Ok(None)
    } else {
        WorkGuard::new(cancellation, "SourceTransposeWitness", 1_000_000_000)
            .map_err(WorkError::into_layout_error)
            .and_then(|work| {
                arena.plan_transpose(
                    view,
                    scenario.pivot,
                    abductions.as_deref(),
                    cancellation,
                    &work,
                    |used| reachability_work = Some(used),
                )
            })
    };
    let (status, center, nodes) = match plan {
        Ok(Some(TransposePlan { center, nodes })) => ("ok", Some(center), nodes),
        Ok(None) => ("ok", None, Vec::new()),
        Err(Error::Cancelled) => ("cancelled", None, Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(Observation {
        status,
        center,
        nodes,
        reachability_work,
        polls: polls.get(),
        positions: arena
            .node_state
            .iter()
            .map(|state| state.top_left.map(point_bits))
            .collect(),
    })
}

fn point_bits(point: Point) -> [String; 2] {
    [point.x, point.y].map(|coordinate| format!("{:016x}", coordinate.to_bits()))
}

#[derive(Deserialize)]
pub struct TransposeExecutionScenario {
    input: TransposeScenario,
    scores: Vec<ScoreEvent>,
}

#[derive(Deserialize, Serialize)]
struct ScoreEvent {
    pivot: usize,
    value: String,
    polls: usize,
    error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Execution {
    stage_work: Option<i64>,
    stage_status: &'static str,
    changed: Option<bool>,
    size: Vec<[String; 2]>,
    cell: String,
    nodes: Vec<usize>,
    edges: Vec<usize>,
    cluster: Option<ClusterState>,
}

#[derive(Serialize)]
struct ClusterState(Option<Arrangement>, Option<Arrangement>, String);

#[derive(Serialize)]
struct ExecutionObservation {
    execution: Execution,
    polls: usize,
    positions: Vec<Option<[String; 2]>>,
}

pub fn transpose_execution_checkpoints(
    scenarios: Vec<TransposeExecutionScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        scenarios
            .iter()
            .map(observe_execution)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe_execution(scenario: &TransposeExecutionScenario) -> Result<ExecutionObservation, Error> {
    let input = &scenario.input;
    let (mut arena, view) = input.arena()?;
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        input
            .cancel_at
            .filter(|&at| current >= at)
            .map(|_| CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let abductions = input.abductions();
    let request = TransposeRequest {
        view,
        edge_abductions: abductions.as_deref(),
        cancellation,
    };
    let mut scores = scenario.scores.iter();
    let mut score = |_: &mut GraphArena, _: &TransposeRequest<'_>, pivot| {
        let event = scores.next().ok_or(Error::InvalidGraph)?;
        if event.pivot != pivot {
            return Err(Error::InvalidGraph);
        }
        for _ in 0..event.polls {
            cancellation.reason();
        }
        if event.error.is_empty() {
            u64::from_str_radix(&event.value, 16)
                .map(f64::from_bits)
                .map_err(|_| Error::InvalidGraph)
        } else if event.error == "cancelled" {
            Err(Error::Cancelled)
        } else if event.error == "limit" {
            Err(Error::WorkLimit)
        } else {
            Err(Error::InvalidGraph)
        }
    };
    let mut stage_work = None;
    let result = match WorkGuard::new(
        cancellation,
        "SourceTransposeWitness",
        input.limit.unwrap_or(1_000_000_000),
    ) {
        Ok(mut work) => {
            let result = if input.all {
                arena
                    .transpose_all_with_score(&request, &mut work, &mut score)
                    .map(|()| None)
            } else {
                arena
                    .transpose_with_score(&request, input.pivot, &mut work, &mut score)
                    .map(Some)
            };
            stage_work = Some(work.used());
            result
        }
        Err(error) => Err(error.into_layout_error()),
    };
    if scores.next().is_some() {
        return Err(Error::InvalidGraph);
    }
    let (stage_status, changed) = match result {
        Ok(changed) => ("ok", changed),
        Err(Error::Cancelled) => ("cancelled", None),
        Err(Error::WorkLimit) => ("limit", None),
        Err(_) => ("invalid", None),
    };
    Ok(ExecutionObservation {
        execution: Execution {
            stage_work,
            stage_status,
            changed,
            size: arena
                .ordered_graph
                .nodes
                .iter()
                .map(|node| {
                    [node.width, node.height].map(|size| format!("{:016x}", size.to_bits()))
                })
                .collect(),
            cell: format!("{:016x}", arena.view(view).cell_size.to_bits()),
            nodes: arena.view(view).nodes.clone(),
            edges: arena.view(view).edges.clone(),
            cluster: arena.cluster_records.first().map(|cluster| {
                ClusterState(
                    cluster.arrangement,
                    cluster.desired_arrangement,
                    format!("{:016x}", cluster.padding.to_bits()),
                )
            }),
        },
        polls: polls.get(),
        positions: arena
            .node_state
            .iter()
            .map(|state| state.top_left.map(point_bits))
            .collect(),
    })
}
