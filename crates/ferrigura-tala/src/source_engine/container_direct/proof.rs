// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{OrientationContext, OrientationTrial, direct_axes};
use crate::Error;
use crate::layout_graph::Direction;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::SequenceEdgeFacts;
use crate::limits::{CancelReason, Cancellation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerDirectScenario {
    graph: TreePreprocessInput,
    container: Option<usize>,
    direction: Option<Direction>,
    trial: Option<OrientationTrial>,
    #[serde(default)]
    invisible: Vec<usize>,
    #[serde(default)]
    detached: Vec<usize>,
    active_edges: Option<Vec<usize>>,
    cancel_at: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    mirror: [bool; 2],
    trial: Option<OrientationTrial>,
    disabled: bool,
    polls: usize,
    failure: Option<&'static str>,
}

/// Observes the exact Go-matched direction/vote selection before mutation.
///
/// # Errors
/// Returns an error if the fixture graph or a slot is malformed.
pub fn container_direct_checkpoint(
    input: ContainerDirectScenario,
) -> Result<impl Serialize, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    if let Some(direction) = input.direction {
        arena
            .directions_mut(view)
            .insert(input.container, direction);
    }
    for node in input.detached {
        arena
            .node_state
            .get_mut(node)
            .ok_or(Error::InvalidGraph)?
            .graph = None;
    }
    for edge in input.invisible {
        if edge >= arena.ordered_graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        arena.sequence_edge_facts.insert(
            edge,
            SequenceEdgeFacts {
                invisible: true,
                ..SequenceEdgeFacts::default()
            },
        );
    }
    if let Some(edges) = input.active_edges {
        if edges
            .iter()
            .any(|&edge| edge >= arena.ordered_graph.edges.len())
        {
            return Err(Error::InvalidGraph);
        }
        arena.view_mut(view).edges = edges;
    }

    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut output = Capture {
        mirror: [false; 2],
        trial: input.trial,
        disabled: false,
        polls: 0,
        failure: None,
    };
    let result = (|| {
        output.disabled = OrientationContext::preflight(&arena, view, cancellation)?.disabled;
        output.mirror = direct_axes(
            &arena,
            view,
            input.container,
            output.trial.as_mut(),
            cancellation,
        )?;
        Ok(())
    })();
    match result {
        Ok(()) => {}
        Err(Error::Cancelled) => output.failure = Some("cancelled"),
        Err(error) => return Err(error),
    }
    output.polls = polls.get();
    Ok(output)
}

#[cfg(test)]
mod tests;
