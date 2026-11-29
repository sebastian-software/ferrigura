// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{AxisGeometry, CompactionAxis, candidates::CandidateMoves};
use crate::{
    Error, Point,
    layout_graph::source_trees::{TreePreprocessInput, source_fixture},
    limits::{CancelReason, Cancellation},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionCompactionScenario {
    graph: TreePreprocessInput,
    axis: CompactionAxis,
    include_sizes: bool,
    factor: f64,
    cell: f64,
    cancel_at: usize,
    visibility_only: bool,
    candidate: Option<CandidateInput>,
    #[serde(default)]
    edge_sizes: Vec<[f64; 2]>,
    #[serde(default)]
    loop_offsets: Vec<(usize, [f64; 4])>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CandidateInput {
    node: usize,
    incoming: Vec<usize>,
    floor_decrease: i32,
}

#[derive(Serialize)]
struct Capture {
    positions: Vec<Option<Point>>,
    visibility: Vec<[i64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidates: Option<Vec<Point>>,
    polls: usize,
    failure: Option<&'static str>,
}

/// Observes source visibility, candidate generation, or transition compaction.
///
/// # Errors
/// Returns a translation error if fixture topology or metadata is invalid.
pub fn transition_compaction_checkpoint(
    input: TransitionCompactionScenario,
) -> Result<impl Serialize, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).cell_size = input.cell;
    for (edge, [width, height]) in arena.ordered_graph.edges.iter_mut().zip(input.edge_sizes) {
        edge.min_width = width;
        edge.min_height = height;
    }
    for (slot, offsets) in input.loop_offsets {
        arena.node_state[slot].loop_offsets = Some(offsets);
    }
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut visibility = Vec::new();
    let mut candidates = None;
    let geometry = AxisGeometry {
        axis: input.axis,
        include_sizes: input.include_sizes,
    };
    let run = if let Some(request) = input.candidate {
        candidates = Some(Vec::new());
        arena
            .compaction_candidates(
                view,
                request.node,
                request.floor_decrease,
                CandidateMoves {
                    geometry,
                    factor: input.factor,
                    incoming: &request.incoming,
                    cancellation,
                },
            )
            .map(|moves| candidates = Some(moves))
    } else if input.visibility_only {
        arena
            .compaction_visibility(view, geometry, cancellation)
            .map(|behind| {
                let nodes = &arena.view(view).nodes;
                for &from in nodes {
                    for &to in nodes {
                        if behind[to].contains(&from) {
                            visibility
                                .push([from, to].map(|node| arena.ordered_graph.nodes[node].id));
                        }
                    }
                }
            })
    } else {
        arena.compact_source_transition(
            view,
            input.axis,
            input.include_sizes,
            input.factor,
            cancellation,
        )
    };
    Ok(Capture {
        positions: arena.node_state.iter().map(|node| node.top_left).collect(),
        visibility,
        candidates,
        polls: polls.get(),
        failure: match run {
            Ok(()) => None,
            Err(Error::Cancelled) => Some("cancelled"),
            Err(Error::WorkLimit) => Some("limit"),
            Err(Error::InvalidGraph) => Some("invalid"),
            Err(error) => return Err(error),
        },
    })
}
