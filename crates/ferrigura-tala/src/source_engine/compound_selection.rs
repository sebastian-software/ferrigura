// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/layout.go (compound placement and route refinement).

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{SourceStartup, compound_candidate, ordinary_seed::SourceSeed};
use crate::Error;
use crate::layout_graph::source_views::GraphArena;
use crate::limits::Cancellation;
use crate::seed_selection::Scored;

pub(super) fn consider(
    input: &GraphArena,
    incumbent: &Scored<SourceSeed>,
    cancellation: Cancellation<'_>,
) -> Result<Option<Scored<SourceSeed>>, Error> {
    let original = &incumbent.candidate.workspace.arena;
    let seed = incumbent.candidate.workspace.seed;
    let selected = refine(cancellation, || {
        let Some(arena) =
            compound_candidate::propose_compound_candidate(original, cancellation, |_, _| {})?
        else {
            return Ok(None);
        };
        let workspace = SourceStartup::new(arena, seed);
        let proposal = SourceSeed::evaluate(workspace, input, cancellation)?;
        Ok(proposal
            .score
            .compare(incumbent.score)
            .is_lt()
            .then_some(proposal))
    })?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let preserved = refine(cancellation, || {
        let arena = original
            .preserve_source_compound_routes(&selected.candidate.workspace.arena, cancellation)?;
        let workspace = SourceStartup::new(arena, seed);
        SourceSeed::evaluate(workspace, input, cancellation).map(Some)
    })?;
    Ok(Some(preserved.unwrap_or(selected)))
}

fn refine<T>(
    cancellation: Cancellation<'_>,
    build: impl FnOnce() -> Result<Option<T>, Error>,
) -> Result<Option<T>, Error> {
    let result = catch_unwind(AssertUnwindSafe(build));
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    match result {
        Ok(Ok(candidate)) => Ok(candidate),
        Ok(Err(Error::Cancelled)) => Err(Error::Cancelled),
        Ok(Err(_)) | Err(_) => Ok(None),
    }
}
