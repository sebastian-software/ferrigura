// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/{compound_admission,compound_candidate}_test.go.

use serde::{Deserialize, Serialize};

use super::{compound_cross_axis_detours, propose_compound_candidate, routed_proof::WireSnapshot};
use crate::{
    Error,
    limits::{CancelReason, Cancellation},
};

#[derive(Deserialize)]
pub struct CompoundAdmissionScenario {
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "case", rename_all = "kebab-case")]
enum Operation {
    WholeBlocks { states: Vec<WireSnapshot> },
    WiderLanes { input: WireSnapshot },
    CancelledCandidate { input: WireSnapshot },
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
enum Outcome {
    Floors(Floors),
    Candidate(Candidate),
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Floors {
    detours: Vec<usize>,
    input_intact: bool,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Candidate {
    placed: Option<WireSnapshot>,
    detours: Option<[usize; 2]>,
    selected_incumbent: bool,
    input_intact: bool,
    cancelled: bool,
}

/// Observes native compound proposal evaluation before routing.
/// # Errors
/// Returns a codec, geometry or native resource error from the evaluated candidate.
pub fn source_compound_admission_checkpoints(
    cases: Vec<CompoundAdmissionScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(case: CompoundAdmissionScenario) -> Result<Outcome, Error> {
    match case.operation {
        Operation::WholeBlocks { states } => {
            let mut detours = Vec::with_capacity(states.len());
            let mut input_intact = true;
            for state in states {
                let arena = state.decode()?;
                let before = WireSnapshot::read(&arena)?;
                detours.push(compound_cross_axis_detours(&arena, arena.root())?);
                input_intact &= before == WireSnapshot::read(&arena)?;
            }
            Ok(Outcome::Floors(Floors {
                detours,
                input_intact,
            }))
        }
        Operation::WiderLanes { input } => candidate(input, false).map(Outcome::Candidate),
        Operation::CancelledCandidate { input } => candidate(input, true).map(Outcome::Candidate),
    }
}

fn candidate(input: WireSnapshot, cancel: bool) -> Result<Candidate, Error> {
    let incumbent = input.decode()?;
    let before = WireSnapshot::read(&incumbent)?;
    let reason = || cancel.then_some(CancelReason::Cancelled);
    let mut placed = None;
    let mut detours = None;
    let result =
        propose_compound_candidate(&incumbent, Cancellation::Signal(&reason), |arena, lanes| {
            placed = Some(WireSnapshot::read(arena));
            detours = Some(lanes);
        });
    let (selected_incumbent, cancelled) = match result {
        Ok(candidate) => (candidate.is_none(), false),
        Err(Error::Cancelled) => (false, true),
        Err(error) => return Err(error),
    };
    Ok(Candidate {
        placed: placed.transpose()?,
        detours,
        selected_incumbent,
        input_intact: before == WireSnapshot::read(&incumbent)?,
        cancelled,
    })
}

#[cfg(test)]
mod tests;
