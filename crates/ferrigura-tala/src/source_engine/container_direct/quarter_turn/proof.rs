// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{
    CompactionBoundary, InteriorScope, OrientationContext, OrientationTrial, TransitionAxis,
    orient_source_interior,
};
use crate::layout_graph::Direction;
use crate::layout_graph::leaf_clusters::Arrangement;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::{ClusterId, ClusterView, GraphArena};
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
    transitions: Vec<TransitionInput>,
}

#[derive(Deserialize)]
struct ClusterInput {
    vessel: usize,
    members: Vec<usize>,
    arrangement: Arrangement,
    desired: Arrangement,
    padding: f64,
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
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Failure {
    Cancelled,
    Limit,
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
            vessel: Some(cluster.vessel),
            nodes: cluster.members,
            arrangement: Some(cluster.arrangement),
            desired_arrangement: Some(cluster.desired),
            padding: cluster.padding,
            ..ClusterView::default()
        });
    }

    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut transitions = input.transitions.into_iter().peekable();
    let mut accepted = 0;
    let mut trial = input.trial;
    let mut work = 0;
    let run = (|| {
        let orientation = OrientationContext::preflight(&arena, view, cancellation)?;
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
            Some(&mut |arena, view, axis, boundary| {
                if arena.view(view).cell_size != 1.0 {
                    return Err(Error::InvalidGraph);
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
    })
}

fn origins(arena: &GraphArena) -> Vec<Option<Point>> {
    arena.node_state.iter().map(|node| node.top_left).collect()
}

#[cfg(test)]
mod tests;
