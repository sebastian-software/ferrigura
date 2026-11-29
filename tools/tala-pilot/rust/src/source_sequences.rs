use std::error::Error;
use std::io::{Read, Write};

use ferrigura_tala::layout_graph::source_sequences::{
    StepGraph, StepNode, StepPresentation, StepTransition,
    build_sequence_geometry, compatible_step_geometry, identify_sequences,
};
use ferrigura_tala::layout_graph::{SequenceGeometry, StepBody};
use ferrigura_tala::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Graph {
    nodes: Vec<Node>,
    edges: Vec<StepTransition>,
    children: Vec<usize>,
    rightward: bool,
}

#[derive(Deserialize)]
struct Node {
    facts: StepNode,
    presentation: StepPresentation,
    incident: Vec<usize>,
}

#[derive(Serialize)]
struct Sequence {
    steps: Vec<usize>,
    bodies: Vec<StepBody>,
    vessel: SequenceGeometry,
}

impl StepGraph for Graph {
    fn step_node(&self, node: usize) -> Option<StepNode> {
        self.nodes.get(node).map(|node| node.facts)
    }

    fn step_edge(&self, edge: usize) -> Option<StepTransition> {
        self.edges.get(edge).copied()
    }

    fn incidence(&self, node: usize) -> &[usize] {
        &self.nodes[node].incident
    }

    fn rightward_row(&self, _: usize) -> bool {
        self.rightward
    }
}

pub fn run(input: impl Read, output: impl Write) -> Result<(), Box<dyn Error>> {
    let cases: Vec<Graph> = serde_json::from_reader(input)?;
    let mut results = Vec::with_capacity(cases.len());
    for graph in cases {
        let mut work = WorkGuard::acquire(
            Some(Cancellation::None),
            "IdentifySequences",
            MAX_ENGINE_WORK_UNITS,
        )?;
        let runs = identify_sequences(&graph, &graph.children, &mut work, &|nodes, work| {
            let steps = nodes
                .iter()
                .map(|&node| graph.nodes[node].presentation.clone())
                .collect::<Vec<_>>();
            compatible_step_geometry(&steps, work)
        })?;
        let sequences = runs
            .into_iter()
            .map(|steps| {
                let mut bodies = steps
                    .iter()
                    .map(|&node| graph.nodes[node].presentation.body)
                    .collect::<Vec<_>>();
                let vessel = build_sequence_geometry(&mut bodies);
                Sequence {
                    steps,
                    bodies,
                    vessel,
                }
            })
            .collect::<Vec<_>>();
        results.push(sequences);
    }
    serde_json::to_writer(output, &results)?;
    Ok(())
}
