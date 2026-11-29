// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::super::prepare::PreparedNodeScore;
use super::super::{GraphArena, SourceEdgeLengthOptions};
use crate::Error;
use crate::context::Cancellation;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::{
    ClusterId, HerdId, SequenceEdgeFacts, SequenceId, SourceEdgeAbduction,
};
use crate::placement_cost::poll::ScoringPoll;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFlowScenario {
    graph: TreePreprocessInput,
    pivot: usize,
    cell_size: f64,
    hidden_edges: Vec<usize>,
    table_edges: Vec<usize>,
    neighbors: Option<Vec<[usize; 2]>>,
    incident: Vec<usize>,
    skip: String,
    abductions: Option<Vec<[Option<usize>; 5]>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    continuity: String,
    turn_cost: String,
}

pub fn source_flow_checkpoints(
    scenarios: Vec<SourceFlowScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        scenarios
            .iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(input: &SourceFlowScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).cell_size = input.cell_size;
    for &slot in &input.hidden_edges {
        arena.sequence_edge_facts.insert(
            slot,
            SequenceEdgeFacts {
                invisible: true,
                ..Default::default()
            },
        );
    }
    for &slot in &input.table_edges {
        arena.edge_columns.insert(slot, [Some(1), None]);
    }
    arena.ordered_graph.nodes[input.pivot]
        .incident_edges
        .clone_from(&input.incident);
    let abductions = input
        .abductions
        .as_ref()
        .map(|records| {
            records
                .iter()
                .map(
                    |&[edge, original_from, original_to, current_from, current_to]| {
                        Ok(SourceEdgeAbduction {
                            identity: SourceEdgeAbduction::new_identity(),
                            edge: edge.ok_or(Error::InvalidGraph)?,
                            original_from,
                            original_to,
                            current_from,
                            current_to,
                        })
                    },
                )
                .collect::<Result<Vec<_>, Error>>()
        })
        .transpose()?;
    let options = SourceEdgeLengthOptions {
        abductions: abductions.as_deref(),
        penalize_direction: false,
        ..SourceEdgeLengthOptions::POSITIONED
    };
    let poll = ScoringPoll::new(Cancellation::None).map_err(crate::Error::from_cancellation)?;
    let mut scratch = arena
        .source_prepare_node_score(input.pivot, options, &poll)
        .map_err(crate::Error::from_cancellation)?;
    let prepared = &mut scratch.prepared;
    if let Some(replacements) = &input.neighbors {
        if replacements.len() != prepared.edges.len() {
            return Err(Error::InvalidGraph);
        }
        for (edge, &nodes) in prepared.edges.iter_mut().zip(replacements) {
            edge.replacements = nodes;
        }
    }
    match input.skip.as_str() {
        "cluster" => arena.node_state[input.pivot].cluster = Some(ClusterId(0)),
        "sequence" => arena.node_state[input.pivot].sequence = Some(SequenceId(0)),
        "herd" => arena.node_state[input.pivot].herd = Some(HerdId(0)),
        "unplaced" => arena.node_state[input.pivot].top_left = None,
        "" => {}
        _ => return Err(Error::InvalidGraph),
    }
    Ok(run(&mut arena, input.pivot, prepared))
}

fn run(arena: &mut GraphArena, pivot: usize, prepared: &PreparedNodeScore) -> Observation {
    let result = arena.source_flow_continuity(pivot, prepared);
    let view = arena.root();
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    Observation {
        continuity: bits(result),
        turn_cost: bits(arena.view(view).routing_costs().turn),
    }
}
