// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{layout,seedgraph,result}.go.

use std::collections::HashSet;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{SourceStartup, projection::SourceLayoutBindings};
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::limits::Cancellation;
use crate::seed_selection::{
    AttemptError, LayoutScore, Scored, SeedPlan, Selected, SelectionError,
};
use crate::{Error, Graph, Options};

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
    layout: super::SourceLayout,
    #[serde(skip_serializing_if = "Option::is_none")]
    compacted: Option<bool>,
}

/// Reports the actual native seed attempts and the ordinary winner before
/// optional layout or routing refinements run.
///
/// # Errors
/// Returns an error for invalid options or when no seed produces a valid layout.
pub fn ordinary_seed_checkpoint(input: OrdinarySeedScenario) -> Result<impl Serialize, Error> {
    seed_checkpoint(input, false)
}

/// Observes the same native seed selection followed by the optional compact hierarchy trial.
/// # Errors
/// Returns an error for invalid options or when no seed produces a valid layout.
pub fn compact_seed_checkpoint(input: OrdinarySeedScenario) -> Result<impl Serialize, Error> {
    seed_checkpoint(input, true)
}

fn seed_checkpoint(
    input: OrdinarySeedScenario,
    compact: bool,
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
    let trial = if compact {
        super::compact_hierarchy::consider(
            &arena,
            selected.seed,
            &selected.result,
            Cancellation::None,
        )?
    } else {
        None
    };
    let compacted = compact.then_some(trial.is_some());
    let result = trial.unwrap_or(selected.result);
    let candidate = result.candidate;
    let layout = bindings.project(
        &candidate.workspace.arena,
        candidate.workspace.arena.root(),
        &candidate.consumed_sequence_edges,
        Cancellation::None,
    )?;
    Ok(OrdinarySeedReceipt {
        attempts: attempts.into_inner().expect("seed receipt lock"),
        winner: WinnerReceipt {
            seed: selected.seed,
            score: result.score.into(),
        },
        layout,
        compacted,
    })
}
