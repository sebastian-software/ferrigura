// SPDX-License-Identifier: MPL-2.0
// Live-Go checkpoint for the OptimizeCluster placement vote and flip operation.

use serde::{Deserialize, Serialize};
use std::cell::Cell;

use super::super::{
    ClusterId, ClusterView, GraphArena, SourceEdgeAbduction,
    combine::proof::CombineSubgraphScenario,
};
use crate::layout_graph::Arrangement;
use crate::limits::{CancelReason, Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CandidateAbduction {
    edge: usize,
    original: [Option<usize>; 2],
    current: [Option<usize>; 2],
}

/// Authored and current ownership plus a positioned source cluster to compare.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterFlipScenario {
    graph: CombineSubgraphScenario,
    owner: usize,
    #[serde(default)]
    cell_size: f64,
    node_owners: Vec<Option<usize>>,
    vessel: usize,
    members: Vec<usize>,
    container: Option<usize>,
    arrangement: Arrangement,
    desired: Arrangement,
    padding: f64,
    fixed_size: bool,
    abductions: Vec<CandidateAbduction>,
    center_trials: Vec<bool>,
}

/// Positioned cluster and a bound on its inherited placement-transaction guard.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterFlipStageScenario {
    fixture: ClusterFlipScenario,
    limit: i64,
    cancel_at: usize,
}

#[derive(Serialize)]
struct StageObservation {
    status: &'static str,
    changed: bool,
    polls: usize,
    used: i64,
    #[serde(rename = "final")]
    final_geometry: CandidateState,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CandidateState {
    arrangement: Option<Arrangement>,
    desired: Option<Arrangement>,
    padding: String,
    nodes: Vec<[Option<String>; 4]>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    owner: usize,
    external: Vec<usize>,
    desired: Option<Arrangement>,
    requests_flip: bool,
    candidates: Vec<CandidateState>,
}

impl ClusterFlipScenario {
    fn arena(&self) -> Result<(GraphArena, ClusterId), Error> {
        let (mut arena, views) = self.graph.arena()?;
        let all_views = [arena.root()].into_iter().chain(views).collect::<Vec<_>>();
        let owner = *all_views.get(self.owner).ok_or(Error::InvalidGraph)?;
        arena.view_mut(owner).cell_size = self.cell_size;
        if self.node_owners.len() != arena.node_state.len() {
            return Err(Error::InvalidGraph);
        }
        for (state, &source) in arena.node_state.iter_mut().zip(&self.node_owners) {
            state.graph = source
                .map(|slot| all_views.get(slot).copied().ok_or(Error::InvalidGraph))
                .transpose()?;
        }
        let cluster = ClusterId(arena.cluster_records.len());
        let num_nodes = arena.node_state.len();
        if self.vessel >= num_nodes
            || self.container.is_some_and(|slot| slot >= num_nodes)
            || self.members.iter().any(|&member| member >= num_nodes)
            || self.abductions.iter().any(|abduction| {
                abduction.edge >= arena.ordered_graph.edges.len()
                    || abduction
                        .original
                        .iter()
                        .chain(&abduction.current)
                        .flatten()
                        .any(|&slot| slot >= num_nodes)
            })
        {
            return Err(Error::InvalidGraph);
        }
        for &member in &self.members {
            arena.node_state[member].cluster = Some(cluster);
            let parent = arena.ordered_graph.nodes[member].parent;
            if let Some(children) = arena.containers_mut(owner).get_mut(&parent) {
                children.retain(|&child| child != member);
            }
            arena.ordered_graph.nodes[member].parent = None;
        }
        arena.node_state[self.vessel].is_cluster_vessel = true;
        arena.cluster_records.push(ClusterView {
            owner: Some(owner),
            vessel: Some(self.vessel),
            nodes: self.members.clone().into(),
            arrangement: Some(self.arrangement),
            desired_arrangement: Some(self.desired),
            container: self.container,
            fixed_size: self.fixed_size,
            padding: self.padding,
            abductions: self
                .abductions
                .iter()
                .map(|record| SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: record.edge,
                    original_from: record.original[0],
                    original_to: record.original[1],
                    current_from: record.current[0],
                    current_to: record.current[1],
                })
                .collect(),
        });
        arena.clusters_mut(owner).insert(self.vessel, cluster);
        Ok((arena, cluster))
    }

    fn observe(self) -> Result<Observation, Error> {
        let (mut arena, cluster) = self.arena()?;
        let external = arena.cluster_external_connected_nodes(cluster)?;
        let mut work = WorkGuard::new(
            Cancellation::None,
            "OptimizeClusterTransactions",
            1_000_000_000,
        )
        .map_err(crate::limits::WorkError::into_layout_error)?;
        let requested = arena.prepare_cluster_flip(cluster, &mut work)?;
        let desired = arena.cluster_records[cluster.0].desired_arrangement;
        let candidates = self
            .center_trials
            .iter()
            .map(|&center| {
                let (mut arena, cluster) = self.arena()?;
                let request = arena
                    .prepare_cluster_flip(cluster, &mut work)?
                    .ok_or(Error::InvalidGraph)?;
                arena.apply_cluster_flip(cluster, request.original_size, center)?;
                Ok(CandidateState::capture(&arena, cluster))
            })
            .collect::<Result<_, Error>>()?;
        let owner = requested.map_or(self.owner, |request| request.owner.0);
        Ok(Observation {
            owner,
            external,
            desired,
            requests_flip: requested.is_some(),
            candidates,
        })
    }
}

impl CandidateState {
    fn capture(arena: &GraphArena, cluster: ClusterId) -> Self {
        let state = &arena.cluster_records[cluster.0];
        let nodes = arena
            .ordered_graph
            .nodes
            .iter()
            .zip(&arena.node_state)
            .map(|(body, state)| {
                let [x, y] = state
                    .top_left
                    .map(|Point { x, y }| [Some(bits(x)), Some(bits(y))])
                    .unwrap_or_default();
                [x, y, Some(bits(body.width)), Some(bits(body.height))]
            })
            .collect();
        Self {
            arrangement: state.arrangement,
            desired: state.desired_arrangement,
            padding: bits(state.padding),
            nodes,
        }
    }
}

impl ClusterFlipStageScenario {
    fn observe(self) -> Result<StageObservation, Error> {
        let (mut arena, cluster) = self.fixture.arena()?;
        let polls = Cell::new(0);
        let poll = || {
            let current = polls.get() + 1;
            polls.set(current);
            (self.cancel_at > 0 && current >= self.cancel_at).then_some(CancelReason::Cancelled)
        };
        let cancellation = Cancellation::Poll(&poll);
        let (result, used) =
            match WorkGuard::new(cancellation, "AutolayoutTransactions", self.limit) {
                Ok(mut work) => {
                    let result = arena.optimize_cluster_flip(cluster, cancellation, &mut work);
                    (result, work.used())
                }
                Err(error) => (Err(WorkError::into_layout_error(error)), 0),
            };
        let (status, changed) = match result {
            Ok(changed) => ("ok", changed),
            Err(Error::Cancelled) => ("cancelled", false),
            Err(Error::WorkLimit) => ("workLimit", false),
            Err(_) => ("invalid", false),
        };
        Ok(StageObservation {
            status,
            changed,
            polls: polls.get(),
            used,
            final_geometry: CandidateState::capture(&arena, cluster),
        })
    }
}

fn bits(value: f64) -> String {
    format!(
        "{:016x}",
        if value.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            value.to_bits()
        }
    )
}

/// Captures source placement preference and the exact state of requested flips.
/// # Errors
/// Rejects malformed probe topology or a requested trial with no source flip.
pub fn cluster_flip_checkpoints(
    scenarios: Vec<ClusterFlipScenario>,
) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(ClusterFlipScenario::observe)
        .collect::<Result<Vec<_>, _>>()
}

/// Captures final geometry and inherited guard accounting of local cluster flips.
/// # Errors
/// Returns an error for malformed fixture records.
pub fn cluster_flip_stage_checkpoints(
    scenarios: Vec<ClusterFlipStageScenario>,
) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(ClusterFlipStageScenario::observe)
        .collect::<Result<Vec<_>, _>>()
}
