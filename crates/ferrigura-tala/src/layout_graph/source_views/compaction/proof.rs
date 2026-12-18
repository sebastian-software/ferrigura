// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{
    AxisGeometry, CompactionAxis, CompactionCost, CompactionSchedule, CompactionScoreRequest,
    GraphArena, GuardedOptimizerError, RegularCompaction, ScoreCompaction, ViewId,
    candidates::CandidateMoves, shifts::ShiftOptions,
};
use crate::layout_graph::source_views::{RoutingCosts, SourceEdgeAbduction};
use crate::{
    Error, Point,
    layout_graph::source_trees::{TreePreprocessInput, source_fixture},
    limits::{CancelReason, Cancellation, WorkError, WorkErrorKind},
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
    schedule: Option<Vec<ScheduleStep>>,
    scores: Vec<ObservedScore>,
    edge_abductions: Option<Vec<(usize, [Option<usize>; 4])>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduleStep {
    axis: CompactionAxis,
    include_sizes: bool,
    factor: f64,
    move_work_limit: u64,
    use_abductions: bool,
    edit: Option<ScheduleEdit>,
}

#[derive(Deserialize)]
#[serde(tag = "edit", rename_all = "camelCase")]
enum ScheduleEdit {
    HiddenSign { node: usize },
    Routing { field: usize, value: f64 },
    Swap { first: usize, second: usize },
    Resize { node: usize, width: f64 },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObservedScore {
    #[serde(flatten)]
    cost: CompactionCost,
    nodes: Vec<i64>,
    positions: Vec<Option<Point>>,
    polls: usize,
    failure: bool,
    cost_bits: [String; 3],
    score_bits: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled: Option<Vec<bool>>,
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
    let mut scheduled = None;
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
            (cancellation, &polls),
            shift,
            &mut scheduled,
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
        scheduled,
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

// Every recorded request checks the complete native geometry, native scalar
// result and raw cost state against the pinned Go operation.
fn observe_shift(
    arena: &mut GraphArena,
    view: ViewId,
    geometry: AxisGeometry,
    factor: f64,
    (cancellation, polls): (Cancellation<'_>, &Cell<usize>),
    input: ShiftInput,
    scheduled: &mut Option<Vec<bool>>,
) -> Result<bool, Error> {
    let mut scores = input.scores.into_iter();
    let edge_abductions = input.edge_abductions.map(|records| {
        records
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
            .collect::<Vec<_>>()
    });
    let expected_abductions = Cell::new(edge_abductions.as_deref());
    let result = {
        let replay: &mut dyn ScoreCompaction =
            &mut |arena: &mut GraphArena,
                  request: CompactionScoreRequest<'_>,
                  cancellation: Cancellation<'_>| {
                let source = scores.next().ok_or(Error::UnsupportedGraph)?;
                if source.ordinal != polls.get() {
                    return Err(Error::UnsupportedGraph.into());
                }
                verify_observed_score(
                    arena,
                    view,
                    request,
                    cancellation,
                    source,
                    polls,
                    expected_abductions.get(),
                )
            };
        if let Some(steps) = input.schedule {
            let journal = scheduled.insert(Vec::new());
            let before: Vec<_> = arena
                .node_state
                .iter()
                .map(|state| state.top_left)
                .collect();
            let mut schedule = CompactionSchedule::new(view);
            let results: Result<(), Error> = (|| {
                for step in steps {
                    if let Some(edit) = step.edit {
                        edit.apply(arena, view)?;
                    }
                    let abductions = if step.use_abductions {
                        edge_abductions.as_deref()
                    } else {
                        None
                    };
                    expected_abductions.set(abductions);
                    journal.push(schedule.run(
                        arena,
                        RegularCompaction {
                            axis: step.axis,
                            include_sizes: step.include_sizes,
                            factor: step.factor,
                            edge_abductions: abductions,
                            move_work_limit: step.move_work_limit,
                        },
                        cancellation,
                        replay,
                    )?);
                }
                Ok(())
            })();
            results.map(|()| {
                !arena
                    .node_state
                    .iter()
                    .map(|state| state.top_left)
                    .eq(before)
            })
        } else if input.full {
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
    polls: &Cell<usize>,
    abductions: Option<&[SourceEdgeAbduction]>,
) -> Result<f64, GuardedOptimizerError> {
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
        return Err(Error::UnsupportedGraph.into());
    }
    let actual = arena.score_source_compaction(request, cancellation);
    let count = polls.get() - source.ordinal;
    let expected_bits = read_bits(&source.score_bits)?;
    let expected_costs = source
        .cost_bits
        .each_ref()
        .map(|encoded| read_bits(encoded));
    let actual_costs = routing_costs(arena, view).map(f64::to_bits);
    let matched = match actual {
        Ok(score) => !source.failure && score.to_bits() == expected_bits,
        Err(GuardedOptimizerError::Scoring(WorkError {
            kind: WorkErrorKind::Cancelled(_),
            ..
        })) => source.failure,
        Err(_) => false,
    };
    if !matched || count != source.polls || actual_costs.into_iter().map(Ok).ne(expected_costs) {
        eprintln!(
            "score {:?} from {:?}: expected bits {:016x}, actual {:?}; polls expected {}, got {}; costs expected {:?}, got {:?}",
            request.cost,
            source.nodes,
            expected_bits,
            actual,
            source.polls,
            count,
            expected_costs,
            actual_costs
        );
        return Err(Error::UnsupportedGraph.into());
    }
    actual
}

fn read_bits(encoded: &str) -> Result<u64, Error> {
    u64::from_str_radix(encoded, 16).map_err(|_| Error::InvalidGraph)
}

fn routing_costs(arena: &GraphArena, view: ViewId) -> [f64; 3] {
    let RoutingCosts {
        crossing,
        turn,
        non_center_port,
    } = arena.view(view).routing_costs();
    [crossing, turn, non_center_port]
}

impl ScheduleEdit {
    fn apply(self, arena: &mut GraphArena, view: ViewId) -> Result<(), Error> {
        match self {
            Self::HiddenSign { node } => {
                let point = arena.node_state[node]
                    .top_left
                    .as_mut()
                    .ok_or(Error::InvalidGraph)?;
                point.y = -0.0;
            }
            Self::Routing { field, value } => {
                let mut costs = arena.view_mut(view).routing_costs_mut();
                match field {
                    0 => costs.crossing = value,
                    1 => costs.turn = value,
                    2 => costs.non_center_port = value,
                    _ => return Err(Error::InvalidGraph),
                }
            }
            Self::Swap { first, second } => arena.view_mut(view).nodes.swap(first, second),
            Self::Resize { node, width } => arena.ordered_graph.nodes[node].width = width,
        }
        Ok(())
    }
}
