// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{layout,seedgraph,result}.go.

use std::collections::HashSet;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{SourceStartup, container_direct::OrientationTrial, projection::SourceLayoutBindings};
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::limits::Cancellation;
use crate::seed_selection::{
    AttemptError, LayoutScore, Scored, SeedPlan, Selected, SelectionError,
};
use crate::{Error, Graph, Options};

struct OrdinaryCandidate {
    arena: GraphArena,
    orientation: OrientationTrial,
    consumed_sequence_edges: HashSet<i64>,
}

fn run_local_seeds(
    input: &GraphArena,
    plan: &SeedPlan,
    cancelled: impl Fn() -> bool + Sync,
    observe: impl Fn(usize, &Scored<OrdinaryCandidate>) + Sync,
) -> Result<Selected<OrdinaryCandidate>, Error> {
    plan.coordinate(&cancelled, |index, seed| {
        let poll = || cancelled().then_some(crate::limits::CancelReason::Cancelled);
        let cancellation = Cancellation::Signal(&poll);
        let workspace = SourceStartup::run_seed(input, seed, None, cancellation, false)?;
        let evaluation = workspace
            .arena
            .evaluate_source_seed_result(input, cancellation)?;
        let score = Scored {
            score: evaluation.score,
            candidate: OrdinaryCandidate {
                arena: workspace.arena,
                orientation: workspace.orientation.unwrap_or_default(),
                consumed_sequence_edges: evaluation.consumed_sequence_edges,
            },
        };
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
}

/// Reports the actual native seed attempts and the ordinary winner before
/// optional layout or routing refinements run.
///
/// # Errors
/// Returns an error for invalid options or when no seed produces a valid layout.
pub fn ordinary_seed_checkpoint(input: OrdinarySeedScenario) -> Result<impl Serialize, Error> {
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
            receipt.source_eligible = result.candidate.orientation.source_eligible;
            receipt.direction_eligible = result.candidate.orientation.direction_eligible;
        },
    )?;
    let candidate = selected.result.candidate;
    let layout = bindings.project(
        &candidate.arena,
        candidate.arena.root(),
        &candidate.consumed_sequence_edges,
        Cancellation::None,
    )?;
    Ok(OrdinarySeedReceipt {
        attempts: attempts.into_inner().expect("seed receipt lock"),
        winner: WinnerReceipt {
            seed: selected.seed,
            score: selected.result.score.into(),
        },
        layout,
    })
}
