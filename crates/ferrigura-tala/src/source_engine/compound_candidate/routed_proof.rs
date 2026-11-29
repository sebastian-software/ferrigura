// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/compound_interior_routes_test.go.

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{GraphArena, propose_compound_candidate};
use crate::Error;
use crate::layout_graph::LayoutGraph;
use crate::limits::{CancelReason, Cancellation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutedCompoundScenario {
    input: WireSnapshot,
    cancel: CancelPoint,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum CancelPoint {
    Never,
    Start,
    FirstThird,
    SecondThird,
    BeforeLast,
}

impl CancelPoint {
    fn at(self, complete: usize) -> usize {
        match self {
            Self::Never => 0,
            Self::Start => 1,
            Self::FirstThird => complete / 3,
            Self::SecondThird => complete * 2 / 3,
            Self::BeforeLast => complete - 1,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireSnapshot {
    graph: String,
    curves: Vec<bool>,
    node_fixed: Vec<[bool; 2]>,
    edge_fixed: Vec<bool>,
}

impl WireSnapshot {
    pub(super) fn read(arena: &GraphArena) -> Result<Self, Error> {
        let root = arena.root();
        let bytes = GraphArena::marshal_source_graph(Some((arena, root)), Some(Cancellation::None))
            .map_err(|_| Error::InvalidGraph)?;
        let curves = arena
            .view(root)
            .edges
            .iter()
            .map(|&slot| arena.ordered_graph.edges[slot].is_curve)
            .collect();
        let node_fixed = arena
            .view(root)
            .nodes
            .iter()
            .map(|&slot| {
                let decor = &arena.ordered_graph.nodes[slot].packing_decoration;
                [decor.label_position_fixed, decor.icon_position_fixed]
            })
            .collect();
        let edge_fixed = arena
            .view(root)
            .edges
            .iter()
            .map(|slot| arena.edge_labels.get(slot).is_some_and(|label| label.fixed))
            .collect();
        Ok(Self {
            graph: String::from_utf8(bytes).map_err(|_| Error::InvalidGraph)?,
            curves,
            node_fixed,
            edge_fixed,
        })
    }

    pub(super) fn decode(self) -> Result<GraphArena, Error> {
        let mut arena = GraphArena::from_layout_graph(LayoutGraph {
            direction: None,
            roots: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
        });
        GraphArena::unmarshal_source_graph(
            self.graph.as_bytes(),
            Some(&mut arena),
            Some(Cancellation::None),
        )
        .map_err(|_| Error::InvalidGraph)?;
        let view = arena.view(arena.root());
        let nodes = view.nodes.clone();
        let edges = view.edges.clone();
        if nodes.len() != self.node_fixed.len()
            || [edges.len(); 2] != [self.curves.len(), self.edge_fixed.len()]
        {
            return Err(Error::InvalidGraph);
        }
        for (slot, [label, icon]) in nodes.into_iter().zip(self.node_fixed) {
            let decor = &mut arena.ordered_graph.nodes[slot].packing_decoration;
            decor.label_position_fixed = label;
            decor.icon_position_fixed = icon;
        }
        for ((slot, curve), fixed) in edges.into_iter().zip(self.curves).zip(self.edge_fixed) {
            arena.ordered_graph.edges[slot].is_curve = curve;
            if let Some(label) = arena.edge_labels.get_mut(&slot) {
                label.fixed = fixed;
            }
        }
        Ok(arena)
    }
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    selected: Option<WireSnapshot>,
    candidate: Option<WireSnapshot>,
    input_intact: bool,
    selected_intact: bool,
    cancelled: bool,
}

/// Observes a raw native compound proposal followed by real route preservation.
/// # Errors
/// Returns errors from the raw graph codec or native candidate pipeline.
pub fn source_routed_compound_checkpoints(
    scenarios: Vec<RoutedCompoundScenario>,
) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(scenario: RoutedCompoundScenario) -> Result<Outcome, Error> {
    let original = scenario.input.decode()?;
    let before = WireSnapshot::read(&original)?;
    let complete = match scenario.cancel {
        CancelPoint::Never | CancelPoint::Start => 0,
        _ => {
            let (complete, polls) = run_compound(&original, 0)?;
            if complete.candidate.is_none() || polls < 6 {
                return Err(Error::InvalidGraph);
            }
            polls
        }
    };
    let (mut outcome, _) = run_compound(&original, scenario.cancel.at(complete))?;
    outcome.input_intact = before == WireSnapshot::read(&original)?;
    Ok(outcome)
}

fn run_compound(original: &GraphArena, cancel_at: usize) -> Result<(Outcome, usize), Error> {
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (cancel_at > 0 && polls.get() >= cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut selected = None;
    let mut selected_intact = true;
    let run = (|| {
        let Some(proposal) = propose_compound_candidate(original, cancellation, |_, _| {})? else {
            return Ok(None);
        };
        selected = Some(WireSnapshot::read(&proposal)?);
        let preserved = original.preserve_source_compound_routes(&proposal, cancellation);
        selected_intact = selected.as_ref() == Some(&WireSnapshot::read(&proposal)?);
        preserved
            .and_then(|candidate| WireSnapshot::read(&candidate))
            .map(Some)
    })();
    let (candidate, cancelled) = match run {
        Ok(result) => (result, false),
        Err(Error::Cancelled) => {
            selected = None;
            (None, true)
        }
        Err(error) => return Err(error),
    };
    Ok((
        Outcome {
            selected,
            candidate,
            input_intact: false,
            selected_intact,
            cancelled,
        },
        polls.get(),
    ))
}

#[cfg(test)]
mod tests;
