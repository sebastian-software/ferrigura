// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCoordinateStageScenario {
    graph: TreePreprocessInput,
    cell_size: f64,
    active_nodes: Option<Vec<usize>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    cell_size: String,
    bodies: Vec<Option<[String; 4]>>,
    routes: Vec<Vec<[String; 2]>>,
    nodes: Vec<usize>,
    edges: Vec<usize>,
}

pub fn source_coordinate_stage_checkpoints(
    fixtures: Vec<SourceCoordinateStageScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        fixtures
            .into_iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(input: SourceCoordinateStageScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).cell_size = input.cell_size;
    if let Some(nodes) = input.active_nodes {
        if nodes.iter().any(|&slot| slot >= arena.node_state.len()) {
            return Err(Error::InvalidGraph);
        }
        arena.view_mut(view).nodes = nodes;
    }
    arena.source_rescale(view);

    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let graph = arena.view(view);
    Ok(Observation {
        cell_size: bits(graph.cell_size),
        bodies: arena
            .ordered_graph
            .nodes
            .iter()
            .zip(&arena.node_state)
            .map(|(body, state)| {
                state
                    .top_left
                    .map(|p| [p.x, p.y, body.width, body.height].map(bits))
            })
            .collect(),
        routes: arena
            .ordered_graph
            .edges
            .iter()
            .enumerate()
            .map(|(slot, _)| {
                arena
                    .edge_routes
                    .get(&slot)
                    .into_iter()
                    .flatten()
                    .map(|&Point { x, y }| [x, y].map(bits))
                    .collect()
            })
            .collect(),
        nodes: graph.nodes.clone(),
        edges: graph.edges.clone(),
    })
}
