// SPDX-License-Identifier: MPL-2.0

use std::{cell::Cell, collections::HashMap};

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::{
    Label,
    source_views::{EdgeEndpointLabels, EdgeLabelState},
};
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceProjectionScenario {
    authored: Graph,
    nodes: Vec<NodeResult>,
    edges: Vec<EdgeResult>,
    consumed: Vec<String>,
    normalize: bool,
    cancel_at: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeResult {
    id: String,
    top_left: Option<Point>,
    size: [f64; 2],
    caption: Option<RawNodeCaption>,
    icon_position: Option<i8>,
    font_size: Option<i32>,
}

#[derive(Deserialize)]
struct RawNodeCaption {
    position: i8,
    size: [f64; 2],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgeResult {
    id: String,
    points: Vec<Point>,
    is_curve: bool,
    caption: Option<RoutedLabel>,
    percentage: f64,
    stroke_width: Option<i32>,
    endpoint_labels: [Option<[f64; 2]>; 2],
}

#[derive(Debug, Serialize)]
struct Observation {
    status: &'static str,
    polls: usize,
    layout: Option<SourceLayout>,
}

/// Project captured Go result records through the ordinary native ABI code.
///
/// # Errors
/// Returns an error if the captured input cannot be translated into the source arena.
pub fn source_projection_checkpoints(
    inputs: Vec<SourceProjectionScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        inputs
            .into_iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(input: SourceProjectionScenario) -> Result<Observation, Error> {
    let translated = LayoutGraph::translate(&input.authored)?;
    let bindings = SourceLayoutBindings::new(&input.authored, &translated)?;
    let node_slots: HashMap<_, _> = translated
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (input.authored.nodes[node.input_index].id.as_str(), slot))
        .collect();
    let edge_slots: HashMap<_, _> = input
        .authored
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (edge.id.as_str(), slot))
        .collect();

    let mut arena = GraphArena::from_layout_graph(translated);
    let view = arena.root();
    arena.view_mut(view).nodes.clear();
    arena.view_mut(view).edges.clear();
    for item in input.nodes {
        let slot = *node_slots
            .get(item.id.as_str())
            .ok_or(Error::InvalidGraph)?;
        arena.view_mut(view).nodes.push(slot);
        let node = &mut arena.ordered_graph.nodes[slot];
        [node.width, node.height] = item.size;
        node.label = item.caption.as_ref().map(|caption| Label {
            text: "node".to_owned(),
            width: caption.size[0],
            height: caption.size[1],
        });
        arena.node_state[slot].top_left = item.top_left;
        arena.node_state[slot].font_size = item.font_size;
        arena.set_decoration_positions(
            slot,
            item.caption.as_ref().map(|caption| caption.position),
            item.icon_position,
        );
    }
    for item in input.edges {
        let slot = *edge_slots
            .get(item.id.as_str())
            .ok_or(Error::InvalidGraph)?;
        arena.view_mut(view).edges.push(slot);
        let edge = &mut arena.ordered_graph.edges[slot];
        edge.label = item.caption.map(|caption| Label {
            text: "edge".to_owned(),
            width: caption.width,
            height: caption.height,
        });
        edge.is_curve = item.is_curve;
        arena.edge_routes.insert(slot, item.points);
        arena.edge_labels.insert(
            slot,
            EdgeLabelState {
                anchor: item.caption.map(|caption| caption.anchor),
                percentage: item.percentage,
                fixed: false,
            },
        );
        arena.edge_endpoint_labels.insert(
            slot,
            EdgeEndpointLabels {
                size: item.endpoint_labels,
                stroke_width: item.stroke_width,
                text_bytes: [0, 0],
            },
        );
    }
    let consumed = input
        .consumed
        .into_iter()
        .map(|id| {
            let slot = *edge_slots.get(id.as_str()).ok_or(Error::InvalidGraph)?;
            Ok(arena.ordered_graph.edges[slot].id)
        })
        .collect::<Result<_, Error>>()?;

    if input.normalize {
        arena.source_normalize(view)?;
    }
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        input
            .cancel_at
            .filter(|&n| n > 0 && current >= n)
            .map(|_| CancelReason::Cancelled)
    };
    let result = bindings.project(&arena, view, &consumed, Cancellation::Poll(&poll));
    let (status, layout) = match result {
        Ok(layout) => ("ok", Some(layout)),
        Err(Error::Cancelled) => ("cancelled", None),
        Err(_) => ("invalid", None),
    };
    Ok(Observation {
        status,
        polls: polls.get(),
        layout,
    })
}
