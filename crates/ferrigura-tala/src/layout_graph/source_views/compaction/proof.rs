// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{
    AxisGeometry, CompactionAxis, CompactionCost, CompactionScoreRequest, GraphArena,
    RegularCompaction, ScoreCompaction, ViewId, candidates::CandidateMoves, shifts::ShiftOptions,
};
use crate::layout_graph::source_views::{RoutingCosts, SourceEdgeAbduction};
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
    shift: Option<ShiftInput>,
    #[serde(default)]
    fixed_origins: Vec<(usize, Point)>,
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShiftInput {
    inflate: bool,
    #[serde(default)]
    full: bool,
    #[serde(default)]
    move_work_limit: u64,
    scores: Vec<ObservedScore>,
    edge_abductions: Option<Vec<(usize, [Option<usize>; 4])>>,
}

#[derive(Deserialize)]
struct ObservedScore {
    #[serde(flatten)]
    cost: CompactionCost,
    nodes: Vec<i64>,
    positions: Vec<Option<Point>>,
    polls: usize,
    failure: bool,
    costs: [f64; 3],
    value: f64,
    ordinal: usize,
}

#[derive(Serialize)]
struct Capture {
    positions: Vec<Option<Point>>,
    visibility: Vec<[i64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidates: Option<Vec<Point>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shifted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    costs: Option<[f64; 3]>,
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
    for (slot, at) in input.fixed_origins {
        arena.ordered_graph.nodes[slot].fixed_top_left = Some(at);
    }
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut visibility = Vec::new();
    let mut candidates = None;
    let mut shifted = None;
    let mut costs = None;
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
    } else if let Some(shift) = input.shift {
        shifted = Some(false);
        let run = observe_shift(
            &mut arena,
            view,
            geometry,
            input.factor,
            cancellation,
            &polls,
            shift,
        );
        costs = Some(routing_costs(&arena, view));
        run.map(|moved| shifted = Some(moved))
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
        shifted,
        costs,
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

// The movement kernel owns all geometry in this proof. The adapter consumes
// only the two scalar score results from Go, independently checking each
// requested group and its complete positioned input at the cost boundary.
fn observe_shift(
    arena: &mut GraphArena,
    view: ViewId,
    geometry: AxisGeometry,
    factor: f64,
    cancellation: Cancellation<'_>,
    polls: &Cell<usize>,
    input: ShiftInput,
) -> Result<bool, Error> {
    let mut scores = input.scores.into_iter();
    let edge_abductions = input.edge_abductions.map(|records| {
        records
            .into_iter()
            .map(
                |(edge, [original_from, original_to, current_from, current_to])| {
                    SourceEdgeAbduction {
                        edge,
                        original_from,
                        original_to,
                        current_from,
                        current_to,
                    }
                },
            )
            .collect::<Vec<_>>()
    });
    let result = {
        let replay: &mut ScoreCompaction<'_> = &mut |arena, request, cancellation| {
            let source = scores.next().ok_or(Error::UnsupportedGraph)?;
            if source.ordinal != polls.get() {
                return Err(Error::UnsupportedGraph);
            }
            verify_observed_score(
                arena,
                view,
                request,
                cancellation,
                source,
                edge_abductions.as_deref(),
            )
        };
        if input.full {
            let before: Vec<_> = arena
                .node_state
                .iter()
                .map(|state| state.top_left)
                .collect();
            arena
                .compact_source_layout_axis(
                    view,
                    RegularCompaction {
                        axis: geometry.axis,
                        include_sizes: geometry.include_sizes,
                        factor,
                        edge_abductions: edge_abductions.as_deref(),
                        move_work_limit: input.move_work_limit,
                    },
                    cancellation,
                    replay,
                )
                .map(|()| {
                    !arena
                        .node_state
                        .iter()
                        .map(|state| state.top_left)
                        .eq(before)
                })
        } else {
            (|| {
                let visible = arena.compaction_visibility(view, geometry, cancellation)?;
                if input.inflate {
                    arena.inflate_compaction_axis(view, geometry, factor, &visible, false)?;
                }
                arena.shift_compaction_subgraphs(
                    view,
                    ShiftOptions {
                        geometry,
                        factor,
                        behind: &visible,
                        edge_abductions: edge_abductions.as_deref(),
                        cancellation,
                    },
                    replay,
                )
            })()
        }
    };
    if scores.next().is_some() {
        return Err(Error::UnsupportedGraph);
    }
    result
}

fn verify_observed_score(
    arena: &mut GraphArena,
    view: ViewId,
    request: CompactionScoreRequest<'_>,
    cancellation: Cancellation<'_>,
    source: ObservedScore,
    abductions: Option<&[SourceEdgeAbduction]>,
) -> Result<f64, Error> {
    if source.cost != request.cost
        || request.view != view
        || request.edge_abductions != abductions
        || !request
            .nodes
            .iter()
            .map(|&node| arena.ordered_graph.nodes[node].id)
            .eq(source.nodes.iter().copied())
        || !arena
            .node_state
            .iter()
            .map(|state| state.top_left)
            .eq(source.positions.iter().copied())
    {
        return Err(Error::UnsupportedGraph);
    }
    let cancelled = (0..source.polls).any(|_| cancellation.reason().is_some());
    if cancelled != source.failure {
        return Err(Error::UnsupportedGraph);
    }
    let [crossing, turn, non_center_port] = source.costs;
    arena.view_mut(view).routing_costs = RoutingCosts {
        crossing,
        turn,
        non_center_port,
    };
    if cancelled {
        Err(Error::Cancelled)
    } else {
        Ok(source.value)
    }
}

fn routing_costs(arena: &GraphArena, view: ViewId) -> [f64; 3] {
    let RoutingCosts {
        crossing,
        turn,
        non_center_port,
    } = arena.view(view).routing_costs;
    [crossing, turn, non_center_port]
}
