// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline_test.go.

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{GraphArena, SourceStartup, pipeline, stage_error, transaction_work};
use crate::Error;
use crate::layout_graph::LayoutGraph;
use crate::limits::Cancellation;

#[derive(Deserialize)]
pub struct SourcePipelineGraph {
    graph: Box<RawValue>,
    seed: i64,
    stage_count: Option<usize>,
}

/// Runs one native engine pipeline over the pinned source GraphJSON input.
///
/// # Errors
/// Returns an error if the fixture cannot be decoded, laid out, or encoded.
pub fn run_source_pipeline_graph(input: SourcePipelineGraph) -> Result<Box<RawValue>, Error> {
    let cancellation = Cancellation::Signal(&|| None);
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(
        input.graph.get().as_bytes(),
        Some(&mut arena),
        Some(cancellation),
    )
    .map_err(|_| Error::InvalidGraph)?;
    let mut workspace = SourceStartup::new(arena, input.seed);
    let mut work = transaction_work(cancellation)?;
    let plan = input
        .stage_count
        .map(|count| {
            pipeline::stage_plan(None)
                .get(..count)
                .ok_or(Error::InvalidGraph)
        })
        .transpose()?;
    pipeline::run_stages(&mut workspace, plan, &mut work, None).map_err(stage_error)?;
    let arena = &workspace.arena;
    let output = GraphArena::marshal_source_graph(Some((arena, arena.root())), Some(cancellation))
        .map_err(|_| Error::InvalidGraph)?;
    let output = String::from_utf8(output).map_err(|_| Error::InvalidGraph)?;
    RawValue::from_string(output).map_err(|_| Error::InvalidGraph)
}

#[cfg(test)]
mod tests;
