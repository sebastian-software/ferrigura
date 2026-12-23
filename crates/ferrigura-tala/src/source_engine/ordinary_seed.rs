// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{layout,seedgraph,result}.go.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    SourceLayout, SourceStartup, compact_hierarchy, loop_clearance, placement_axes,
    projection::SourceLayoutBindings,
};
use crate::layout_graph::{
    LayoutGraph,
    source_views::{GraphArena, SourcePolishAuthored},
};
use crate::limits::{CancelReason, Cancellation};
use crate::quality::LayoutScore;
use crate::seed_selection::{
    AttemptError, LayoutRun, PooledSeedRunner, Scored, SeedPlan, Selected, SelectionError,
};
use crate::{Error, Graph, Options};

#[cfg(any(test, feature = "oracle-probes"))]
mod fixed_layout_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use fixed_layout_proof::source_fixed_layout_checkpoint;

pub(super) struct SourceSeed {
    pub(super) workspace: SourceStartup,
    pub(super) consumed_sequence_edges: HashSet<i64>,
}

impl SourceSeed {
    pub(super) fn evaluate(
        workspace: SourceStartup,
        input: &GraphArena,
        cancellation: Cancellation<'_>,
    ) -> Result<Scored<Self>, Error> {
        let evaluation = workspace
            .arena
            .evaluate_source_seed_result(input, cancellation)?;
        Ok(Scored {
            score: evaluation.score,
            candidate: Self {
                workspace,
                consumed_sequence_edges: evaluation.consumed_sequence_edges,
            },
        })
    }
}

pub(super) fn run_local_seeds(
    input: &GraphArena,
    plan: &SeedPlan,
    cancelled: impl Fn() -> bool + Sync,
    observe: impl Fn(usize, &Scored<SourceSeed>) + Sync,
) -> Result<Selected<SourceSeed>, Error> {
    plan.coordinate(&cancelled, |index, seed| {
        let poll = || cancelled().then_some(crate::limits::CancelReason::Cancelled);
        let cancellation = Cancellation::Signal(&poll);
        let workspace = SourceStartup::run_seed(input, seed, None, cancellation, false)?;
        let score = SourceSeed::evaluate(workspace, input, cancellation)?;
        observe(index, &score);
        Ok(score)
    })
    .map_err(|error| match error {
        SelectionError::Cancelled => Error::Cancelled,
        SelectionError::AllFailed(failures) => failures
            .into_iter()
            .find_map(|failure| match failure.error {
                AttemptError::Failed(error) => Some(error),
                AttemptError::Panicked => None,
            })
            .unwrap_or(Error::InvalidGraph),
    })
}

/// Applies the proposal that changes directions or reserves additional port length.
fn consider_axes(
    original: &GraphArena,
    incumbent: &Scored<SourceSeed>,
    cancellation: Cancellation<'_>,
) -> Result<Option<Scored<SourceSeed>>, Error> {
    let selected = placement_axes::consider(
        &incumbent.candidate.workspace,
        incumbent.score.area,
        cancellation,
        |axes| {
            let workspace = SourceStartup::run_seed_with_axes(
                original,
                axes.seed,
                None,
                cancellation,
                false,
                Some(&axes),
            )?;
            let evaluation = workspace
                .arena
                .evaluate_source_seed_result(original, cancellation)?;
            let area = evaluation.score.area;
            Ok((workspace, evaluation, area))
        },
    )?;
    Ok(selected.map(|(workspace, evaluation)| Scored {
        score: evaluation.score,
        candidate: SourceSeed {
            workspace,
            consumed_sequence_edges: evaluation.consumed_sequence_edges,
        },
    }))
}

fn consider_loop_clearance(
    original: &GraphArena,
    seed: i64,
    incumbent: &Scored<SourceSeed>,
    cancellation: Cancellation<'_>,
) -> Result<Option<Scored<SourceSeed>>, Error> {
    let incumbent = &incumbent.candidate.workspace;
    let compact_spacing = incumbent.hierarchy.placement.compact_spacing;
    let candidate = loop_clearance::consider_loop_clearance(
        original,
        &incumbent.arena,
        cancellation,
        || {
            SourceStartup::run_seed_with_setup(
                original,
                seed,
                None,
                cancellation,
                false,
                |workspace| workspace.enable_loop_clearance(compact_spacing, cancellation),
            )
        },
        |_| {},
    )?;
    Ok(candidate.map(|candidate| Scored {
        score: candidate.score,
        candidate: SourceSeed {
            workspace: candidate.workspace,
            consumed_sequence_edges: candidate.consumed_sequence_edges,
        },
    }))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum SeedTrials {
    None,
    CompactHierarchy,
    Placement,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrdinarySeedScenario {
    graph: Graph,
    graph_seeds: Option<Value>,
    seeds: Option<Vec<i64>>,
    #[serde(default)]
    max_concurrency: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AttemptReceipt {
    index: usize,
    seed: i64,
    score: Option<ScoreReceipt>,
    source_eligible: bool,
    direction_eligible: bool,
}

#[derive(Serialize)]
struct ScoreReceipt {
    penalty: String,
    area: String,
}

impl From<LayoutScore> for ScoreReceipt {
    fn from(score: LayoutScore) -> Self {
        Self {
            penalty: format!("{:016x}", score.penalty.to_bits()),
            area: format!("{:016x}", score.area.to_bits()),
        }
    }
}

#[derive(Serialize)]
struct WinnerReceipt {
    seed: i64,
    score: ScoreReceipt,
}

#[derive(Serialize)]
struct OrdinarySeedReceipt {
    attempts: Vec<AttemptReceipt>,
    winner: WinnerReceipt,
    layout: SourceLayout,
    #[serde(skip_serializing_if = "Option::is_none")]
    compacted: Option<bool>,
}

/// Reports the actual native seed attempts and the ordinary winner before
/// optional layout or routing refinements run.
///
/// # Errors
/// Returns an error for invalid options or when no seed produces a valid layout.
pub fn ordinary_seed_checkpoint(input: OrdinarySeedScenario) -> Result<impl Serialize, Error> {
    seed_checkpoint(input, SeedTrials::None)
}

/// Observes the same native seed selection followed by the optional compact hierarchy trial.
/// # Errors
/// Returns an error for invalid options or when no seed produces a valid layout.
pub fn compact_seed_checkpoint(input: OrdinarySeedScenario) -> Result<impl Serialize, Error> {
    seed_checkpoint(input, SeedTrials::CompactHierarchy)
}

/// Projects the selected source layout after axes, compact spacing and loop clearance trials.
/// # Errors
/// Returns an error for malformed input, cancellation, or failure of every seed.
pub fn source_seed_trials_checkpoint(input: OrdinarySeedScenario) -> Result<impl Serialize, Error> {
    seed_checkpoint(input, SeedTrials::Placement)
}

fn seed_checkpoint(
    input: OrdinarySeedScenario,
    trials: SeedTrials,
) -> Result<OrdinarySeedReceipt, Error> {
    let plan = SeedPlan::from_options(
        input.graph_seeds.as_ref(),
        &Options {
            seeds: input.seeds,
            max_concurrency: input.max_concurrency,
        },
    )
    .map_err(Error::InvalidOptions)?;
    let translated = LayoutGraph::translate(&input.graph)?;
    let bindings = SourceLayoutBindings::new(&input.graph, &translated)?;
    let arena = GraphArena::from_layout_graph(translated);
    let initial = plan
        .seeds()
        .iter()
        .enumerate()
        .map(|(index, &seed)| AttemptReceipt {
            index,
            seed,
            score: None,
            source_eligible: false,
            direction_eligible: false,
        })
        .collect::<Vec<_>>();
    let attempts = Mutex::new(initial);
    let selected = run_local_seeds(
        &arena,
        &plan,
        || false,
        |index, result| {
            let mut attempts = attempts.lock().expect("seed receipt lock");
            let receipt = &mut attempts[index];
            receipt.score = Some(result.score.into());
            let orientation = result.candidate.workspace.orientation.unwrap_or_default();
            receipt.source_eligible = orientation.source_eligible;
            receipt.direction_eligible = orientation.direction_eligible;
        },
    )?;
    let (selected, compacted) = refine_selection(
        supports_measured_route_refinement(&input.graph),
        LayoutScope::Whole {
            centered_branches: true,
        },
        &arena,
        selected,
        trials,
        Cancellation::None,
    )?;
    Ok(OrdinarySeedReceipt {
        attempts: attempts.into_inner().expect("seed receipt lock"),
        winner: WinnerReceipt {
            seed: selected.seed,
            score: selected.result.score.into(),
        },
        layout: project_selection(&bindings, &selected.result.candidate, Cancellation::None)?,
        compacted,
    })
}

pub(crate) fn layout_measured(graph: &Graph, run: &LayoutRun<'_>) -> Result<SourceLayout, Error> {
    layout_measured_pinned(graph, run, &HashMap::new())
}

/// [`layout_measured`] with the top-left corners of the nodes in `pins`, by input id, fixed as D2's
/// `top` and `left` fix them: absolute for a node outside every group, relative to its group for a
/// node inside one.
pub(crate) fn layout_measured_pinned(
    graph: &Graph,
    run: &LayoutRun<'_>,
    pins: &HashMap<String, crate::Point>,
) -> Result<SourceLayout, Error> {
    let poll = || (run.cancelled)().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Signal(&poll);
    let mut translated = LayoutGraph::translate_with_cancellation(graph, cancellation)?;
    for node in &mut translated.nodes {
        node.fixed_top_left = pins.get(&graph.nodes[node.input_index].id).copied();
    }
    let bindings = SourceLayoutBindings::new(graph, &translated)?;
    let arena = Arc::new(GraphArena::from_layout_graph(translated));
    let selected = run_local_seeds_pooled(Arc::clone(&arena), &run.plan, run.cancelled)?;
    let (selected, _) = refine_selection(
        supports_measured_route_refinement(graph),
        LayoutScope::Whole {
            centered_branches: true,
        },
        &arena,
        selected,
        SeedTrials::Placement,
        cancellation,
    )?;
    project_selection(&bindings, &selected.result.candidate, cancellation)
}

fn run_local_seeds_pooled(
    input: Arc<GraphArena>,
    plan: &SeedPlan,
    cancelled: impl Fn() -> bool + Sync,
) -> Result<Selected<SourceSeed>, Error> {
    let runner: PooledSeedRunner<SourceSeed, Error> = Arc::new(move |_index, seed, should_stop| {
        let poll = || should_stop().then_some(crate::limits::CancelReason::Cancelled);
        let cancellation = Cancellation::Signal(&poll);
        let workspace = SourceStartup::run_seed(&input, seed, None, cancellation, false)?;
        SourceSeed::evaluate(workspace, &input, cancellation)
    });
    plan.coordinate_pooled(&cancelled, runner)
        .map_err(|error| match error {
            SelectionError::Cancelled => Error::Cancelled,
            SelectionError::AllFailed(failures) => failures
                .into_iter()
                .find_map(|failure| match failure.error {
                    AttemptError::Failed(error) => Some(error),
                    AttemptError::Panicked => None,
                })
                .unwrap_or(Error::InvalidGraph),
        })
}

fn supports_measured_route_refinement(graph: &Graph) -> bool {
    !graph.edges.is_empty() && graph.edges.len() <= 256 && graph.nodes.len() <= 256
}

pub(super) enum LayoutScope {
    Partial,
    Whole { centered_branches: bool },
}

pub(super) fn refine_selection(
    supports_route_refinements: bool,
    scope: LayoutScope,
    arena: &GraphArena,
    mut selected: Selected<SourceSeed>,
    trials: SeedTrials,
    cancellation: Cancellation<'_>,
) -> Result<(Selected<SourceSeed>, Option<bool>), Error> {
    let mut incumbent = selected.result;
    if trials == SeedTrials::Placement
        && let Some(axes) = consider_axes(arena, &incumbent, cancellation)?
    {
        incumbent = axes;
    }
    let rigid = if trials == SeedTrials::Placement {
        super::compound_selection::consider(arena, &incumbent, cancellation)?
    } else {
        None
    };
    let compound_selected = rigid.is_some();
    let incumbent = rigid.unwrap_or(incumbent);
    let compact = trials != SeedTrials::None;
    let trial = if compact && !compound_selected {
        compact_hierarchy::consider(arena, selected.seed, &incumbent, cancellation)?
    } else {
        None
    };
    let compacted = compact.then_some(trial.is_some());
    let mut result = trial.unwrap_or(incumbent);
    if trials == SeedTrials::Placement
        && !compound_selected
        && supports_route_refinements
        && let Some(clearance) =
            consider_loop_clearance(arena, selected.seed, &result, cancellation)?
    {
        result = clearance;
    }
    if trials == SeedTrials::Placement {
        let selected_arena = &mut result.candidate.workspace.arena;
        selected_arena.order_source_branch_slots(arena, cancellation)?;
        if supports_route_refinements {
            selected_arena.refine_source_selected_routes(selected_arena.root(), cancellation)?;
        }
    }
    if trials == SeedTrials::Placement
        && let LayoutScope::Whole { centered_branches } = scope
    {
        let selected_arena = &mut result.candidate.workspace.arena;
        let authored = SourcePolishAuthored::from_measured(arena);
        selected_arena.tighten_source_pinned_near(selected_arena.root(), &authored);
        selected_arena.clear_source_pinned_frame_neighbor(selected_arena.root(), &authored);
        selected_arena.clear_source_isolated_frame_decoration(selected_arena.root(), &authored);
        selected_arena.clear_source_crowded_captions(selected_arena.root(), &authored);
        selected_arena.clear_source_step_connector_decorations(selected_arena.root(), &authored);
        if supports_route_refinements {
            let authored = super::tree_captions::TreeCaptionSource::measured(arena);
            super::tree_captions::refine_competing_captions(
                selected_arena,
                &authored,
                cancellation,
            )?;
        }
        let authored = super::handoffs::HandoffSource::measured(arena);
        if let Some(handoff) =
            super::handoffs::consider_handoffs(arena, selected_arena, &authored, cancellation)?
        {
            *selected_arena = handoff.arena;
            result.candidate.consumed_sequence_edges = handoff.result.consumed_sequence_edges;
            result.score = handoff.result.score;
        }
        if let Some((centered, evaluation)) = selected_arena.consider_source_centered_branches(
            arena,
            supports_route_refinements && centered_branches,
            cancellation,
        )? {
            *selected_arena = centered;
            result.candidate.consumed_sequence_edges = evaluation.consumed_sequence_edges;
            result.score = evaluation.score;
        }
    }
    selected.result = result;
    Ok((selected, compacted))
}

fn project_selection(
    bindings: &SourceLayoutBindings<'_>,
    candidate: &SourceSeed,
    cancellation: Cancellation<'_>,
) -> Result<SourceLayout, Error> {
    bindings.project(
        &candidate.workspace.arena,
        candidate.workspace.arena.root(),
        &candidate.consumed_sequence_edges,
        cancellation,
    )
}
