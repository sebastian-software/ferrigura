// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, placement_axes.go and direction_agreement.go.

use std::collections::HashSet;

use crate::layout_graph::{Direction, LayoutGraph};
use crate::quality::{PositionedGraph, inspection::inspect_rectangular};
use crate::seed_selection::refinement::TrialFailure;

pub(crate) fn preserves_geometry(
    (before_graph, before): (&LayoutGraph, &PositionedGraph),
    (after_graph, after): (&LayoutGraph, &PositionedGraph),
    distinct_directions: bool,
) -> Result<(), TrialFailure> {
    if distinct_directions {
        let prior = direction_agreement(before_graph, before);
        let next = direction_agreement(after_graph, after);
        if next.distinct <= prior.distinct || next.all < prior.all {
            return Err(TrialFailure::Rejected);
        }
    }
    let prior = inspect_rectangular(before).map_err(|_| TrialFailure::Rejected)?;
    let next = inspect_rectangular(after).map_err(|_| TrialFailure::Rejected)?;
    if next.preserves(&prior) {
        Ok(())
    } else {
        Err(TrialFailure::Rejected)
    }
}

#[derive(Default)]
struct DirectionAgreement {
    distinct: i32,
    all: i32,
}

// Completed bodies are in solver order. The vote uses authored containment,
// rather than routed ports or effective routing ancestry.
fn direction_agreement(graph: &LayoutGraph, drawing: &PositionedGraph) -> DirectionAgreement {
    let mut result = DirectionAgreement::default();
    let mut distinct = HashSet::new();
    for edge in &graph.edges {
        let [from, to] = [edge.from, edge.to];
        let parent = graph.nodes[from].parent;
        if edge.source_arrow == edge.target_arrow || from == to || parent != graph.nodes[to].parent
        {
            continue;
        }
        let direction = parent.map_or(graph.direction, |index| graph.nodes[index].direction);
        let Some(direction) = direction else { continue };
        let [a, b] = [from, to].map(|index| drawing.nodes[index].body);
        let (first, last) = match direction {
            Direction::Top | Direction::Bottom => (a.y + a.height / 2.0, b.y + b.height / 2.0),
            Direction::Left | Direction::Right => (a.x + a.width / 2.0, b.x + b.width / 2.0),
        };
        let mut vote = i32::from(last > first) - i32::from(last < first);
        if matches!(direction, Direction::Top | Direction::Left) {
            vote = -vote;
        }
        result.all += vote;
        if distinct.insert([from, to]) {
            result.distinct += vote;
        }
    }
    result
}

#[cfg(test)]
pub(crate) mod cases;
