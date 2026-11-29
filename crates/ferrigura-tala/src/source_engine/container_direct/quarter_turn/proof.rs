// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{
    CompactionBoundary, InteriorScope, OrientationContext, OrientationTrial, TransitionAxis,
    footprint, orient_source_interior,
};
use crate::layout_graph::Arrangement;
use crate::layout_graph::Direction;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::{ClusterId, ClusterView, GraphArena, SourceEdgeAbduction};
use crate::limits::{CancelReason, Cancellation, WorkGuard};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarterTurnScenario {
    graph: TreePreprocessInput,
    root: Option<usize>,
    directions: Vec<(Option<usize>, Direction)>,
    local_edges: Vec<usize>,
    cell: f64,
    obstacles: bool,
    trial: Option<OrientationTrial>,
    cancel_at: usize,
    limit: i64,
    #[serde(default)]
    clusters: Vec<ClusterInput>,
    #[serde(default)]
    loop_offsets: Vec<(usize, [f64; 4])>,
    #[serde(default)]
    desired_sizes: Vec<(usize, [Option<f64>; 2])>,
    #[serde(default)]
    preflight_edges: Option<Vec<usize>>,
    #[serde(default)]
    watch_cluster: Option<usize>,
    #[serde(default)]
    cancel_on_turn: bool,
    #[serde(default)]
    verify_restoration: bool,
    #[serde(default)]
    measure_footprint: bool,
    transitions: Vec<TransitionInput>,
}

#[derive(Deserialize)]
struct ClusterInput {
    vessel: usize,
    members: Vec<usize>,
    arrangement: Arrangement,
    desired: Arrangement,
    padding: f64,
    #[serde(default)]
    abductions: Vec<(usize, [Option<usize>; 4])>,
    #[serde(default)]
    container: Option<usize>,
    #[serde(default)]
    owned: bool,
}

#[derive(Deserialize)]
struct TransitionInput {
    axis: TransitionAxis,
    before: Vec<Option<Point>>,
    after: Vec<Option<Point>>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    origins: Vec<Option<Point>>,
    sizes: Vec<[f64; 2]>,
    clusters: Vec<(Option<Arrangement>, Option<Arrangement>, f64)>,
    cell: f64,
    turned: bool,
    trial: Option<OrientationTrial>,
    transitions: usize,
    work: i64,
    polls: usize,
    failure: Option<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    maximum_cluster_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restored_storage: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    footprint: Option<[[f64; 2]; 2]>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Failure {
    Cancelled,
    Limit,
}

#[derive(PartialEq)]
struct GeometrySlot {
    origin: Option<Point>,
    address: Option<*const Point>,
    position_identity: u64,
    size: [f64; 2],
}

fn geometry_slots(arena: &GraphArena) -> Vec<GeometrySlot> {
    arena
        .node_state
        .iter()
        .zip(&arena.ordered_graph.nodes)
        .map(|(state, body)| GeometrySlot {
            origin: state.top_left,
            address: state.top_left.as_ref().map(std::ptr::from_ref),
            position_identity: state.position_identity,
            size: [body.width, body.height],
        })
        .collect()
}

#[derive(PartialEq)]
struct ClusterSlot {
    id: ClusterId,
    address: *const ClusterView,
    owner: Option<crate::layout_graph::source_views::ViewId>,
    vessel: Option<usize>,
    nodes: Vec<usize>,
    abductions: Vec<SourceEdgeAbduction>,
    policy: (Option<Arrangement>, Option<Arrangement>, f64),
    container: Option<usize>,
    fixed_size: bool,
}

fn cluster_slots(arena: &GraphArena) -> Vec<ClusterSlot> {
    let mut slots = arena
        .clusters(arena.root())
        .values()
        .map(|&id| {
            let record = &arena.cluster_records[id.0];
            ClusterSlot {
                id,
                address: std::ptr::from_ref(record),
                owner: record.owner,
                vessel: record.vessel,
                nodes: record.nodes.to_vec(),
                abductions: record.abductions.to_vec(),
                policy: (
                    record.arrangement,
                    record.desired_arrangement,
                    record.padding,
                ),
                container: record.container,
                fixed_size: record.fixed_size,
            }
        })
        .collect::<Vec<_>>();
    slots.sort_by_key(|slot| slot.id.0);
    slots
}

/// Checks the source quarter-turn, both native compaction calls, and the
/// candidate transaction against Go's observed axis boundaries.
///
/// # Errors
/// Returns an error if the recorded axis boundary does not match.
pub fn quarter_turn_checkpoint(input: QuarterTurnScenario) -> Result<impl Serialize, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    for (root, direction) in input.directions {
        arena.directions_mut(view).insert(root, direction);
    }
    arena.view_mut(view).edges = input.local_edges;
    arena.view_mut(view).cell_size = input.cell;
    for (slot, offsets) in input.loop_offsets {
        arena.node_state[slot].loop_offsets = Some(offsets);
    }
    for (slot, [width, height]) in input.desired_sizes {
        arena.ordered_graph.nodes[slot].desired_width = width;
        arena.ordered_graph.nodes[slot].desired_height = height;
    }
    for cluster in input.clusters {
        let id = ClusterId(arena.cluster_records.len());
        arena.node_state[cluster.vessel].is_cluster_vessel = true;
        for &node in &cluster.members {
            arena.node_state[node].cluster = Some(id);
        }
        arena.clusters_mut(view).insert(cluster.vessel, id);
        arena.cluster_records.push(ClusterView {
            owner: cluster.owned.then_some(view),
            vessel: Some(cluster.vessel),
            container: cluster.container,
            nodes: cluster.members.into(),
            abductions: cluster
                .abductions
                .into_iter()
                .map(
                    |(edge, [original_from, original_to, current_from, current_to])| {
                        SourceEdgeAbduction {
                            identity: SourceEdgeAbduction::new_identity(),
                            edge,
                            original_from,
                            original_to,
                            current_from,
                            current_to,
                        }
                    },
                )
                .collect(),
            arrangement: Some(cluster.arrangement),
            desired_arrangement: Some(cluster.desired),
            padding: cluster.padding,
            ..ClusterView::default()
        });
    }

    let original_geometry = input
        .verify_restoration
        .then(|| (geometry_slots(&arena), cluster_slots(&arena)));
    let measure =
        |arena: &GraphArena| footprint(arena, view, input.root.ok_or(Error::InvalidGraph)?);
    let initial_footprint = input
        .measure_footprint
        .then(|| measure(&arena))
        .transpose()?;
    let polls = Cell::new(0);
    let maximum_cluster_width = Cell::new(input.watch_cluster.map(|_| 0.0_f64));
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at
            || (input.cancel_on_turn && maximum_cluster_width.get().is_some_and(|n| n > 0.0)))
        .then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut transitions = input.transitions.into_iter().peekable();
    let mut accepted = 0;
    let mut trial = input.trial;
    let mut work = 0;
    let run = (|| {
        let orientation = if let Some(edges) = input.preflight_edges {
            let local = std::mem::replace(&mut arena.view_mut(view).edges, edges);
            let preflight = OrientationContext::preflight(&arena, view, cancellation);
            arena.view_mut(view).edges = local;
            preflight?
        } else {
            OrientationContext::preflight(&arena, view, cancellation)?
        };
        let mut transactions = WorkGuard::new(cancellation, "PlacementTransactions", input.limit)
            .map_err(crate::limits::WorkError::into_layout_error)?;
        let scope = InteriorScope {
            view,
            root: input.root,
            has_ancestor_obstacles: input.obstacles,
            orientation,
        };
        let result = orient_source_interior(
            &mut arena,
            scope,
            trial.as_mut(),
            cancellation,
            &mut transactions,
            Some(&mut |arena: &GraphArena, view, axis, boundary| {
                if arena.view(view).cell_size != 1.0 {
                    return Err(Error::InvalidGraph);
                }
                if let Some(vessel) = input.watch_cluster {
                    let cluster = arena
                        .clusters(view)
                        .get(&vessel)
                        .ok_or(Error::InvalidGraph)?;
                    if arena.cluster_records[cluster.0].arrangement == Some(Arrangement::Row) {
                        let width = arena.ordered_graph.nodes[vessel].width;
                        maximum_cluster_width
                            .set(Some(maximum_cluster_width.get().unwrap_or(0.0).max(width)));
                    }
                }
                match boundary {
                    CompactionBoundary::Before => {
                        if let Some(observed) = transitions.peek()
                            && (observed.axis != axis || observed.before != origins(arena))
                        {
                            return Err(Error::InvalidGraph);
                        }
                    }
                    CompactionBoundary::After => {
                        let observed = transitions.next().ok_or(Error::InvalidGraph)?;
                        if observed.axis != axis || observed.after != origins(arena) {
                            return Err(Error::InvalidGraph);
                        }
                        accepted += 1;
                    }
                }
                Ok(())
            }),
        );
        work = transactions.used();
        result
    })();
    let (turned, failure) = match run {
        Ok(turned) => (turned, None),
        Err(Error::Cancelled) => (false, Some(Failure::Cancelled)),
        Err(Error::WorkLimit) => (false, Some(Failure::Limit)),
        Err(error) => return Err(error),
    };
    if transitions.next().is_some() {
        return Err(Error::InvalidGraph);
    }
    Ok(Capture {
        origins: origins(&arena),
        sizes: arena
            .ordered_graph
            .nodes
            .iter()
            .map(|node| [node.width, node.height])
            .collect(),
        clusters: arena
            .cluster_records
            .iter()
            .map(|c| (c.arrangement, c.desired_arrangement, c.padding))
            .collect(),
        cell: arena.view(view).cell_size,
        turned,
        trial,
        transitions: accepted,
        work,
        polls: polls.get(),
        failure,
        maximum_cluster_width: maximum_cluster_width.get(),
        restored_storage: original_geometry
            .map(|before| before == (geometry_slots(&arena), cluster_slots(&arena))),
        footprint: initial_footprint
            .map(|before| Ok([before, measure(&arena)?]))
            .transpose()?,
    })
}

fn origins(arena: &GraphArena) -> Vec<Option<Point>> {
    arena.node_state.iter().map(|node| node.top_left).collect()
}

#[cfg(test)]
mod tests;
