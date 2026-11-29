// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::{
    Label,
    source_trees::{TreePreprocessInput, source_fixture},
    source_views::EdgeLabelState,
};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCoordinateStageScenario {
    graph: TreePreprocessInput,
    cell_size: f64,
    active_nodes: Option<Vec<usize>>,
    #[serde(default)]
    normalize: bool,
    #[serde(default)]
    labels: Vec<Option<RoutedLabel>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    cell_size: String,
    bodies: Vec<Option<[String; 4]>>,
    routes: Vec<Vec<[String; 2]>>,
    nodes: Vec<usize>,
    edges: Vec<usize>,
    before_labels: Option<Vec<Option<[String; 2]>>>,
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
    for (slot, label) in input.labels.into_iter().enumerate() {
        if let Some(label) = label {
            let edge = arena
                .ordered_graph
                .edges
                .get_mut(slot)
                .ok_or(Error::InvalidGraph)?;
            edge.label = Some(Label {
                text: "caption".to_owned(),
                width: label.width,
                height: label.height,
            });
            arena.edge_labels.insert(
                slot,
                EdgeLabelState {
                    anchor: Some(label.anchor),
                    percentage: label.percentage,
                    fixed: false,
                },
            );
        }
    }
    let bits = |value: f64| {
        let canonical = if value.is_nan() { f64::NAN } else { value };
        format!("{:016x}", canonical.to_bits())
    };
    let before_labels = if input.normalize {
        let labels = arena
            .view(view)
            .edges
            .iter()
            .map(|&edge| {
                Ok(arena
                    .source_route_label_top_left(edge)?
                    .map(|point| [point.x, point.y].map(bits)))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        arena.source_normalize(view)?;
        Some(labels)
    } else {
        arena.source_rescale(view);
        None
    };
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
        before_labels,
    })
}
