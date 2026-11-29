// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::*;
use crate::{Graph, Node, Point, layout_graph::LayoutGraph};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceLabelHostScenario {
    shape: String,
    body: Box,
    caption: [f64; 2],
    is_container: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    inner: [String; 4],
    captions: Vec<[String; 4]>,
    icons: Vec<[String; 4]>,
    tranches: [Vec<i8>; 4],
    tiers: Vec<Option<usize>>,
}

/// Observes raw TALA caption geometry, shape order, and host spaces.
///
/// # Errors
/// Returns an error for an invalid positioned fixture or an unknown shape.
pub fn source_label_host_checkpoints(
    inputs: Vec<SourceLabelHostScenario>,
) -> Result<serde_json::Value, Error> {
    let results = inputs.iter().map(observe).collect::<Result<Vec<_>, _>>()?;
    serde_json::to_value(results).map_err(|_| Error::InvalidGraph)
}

fn observe(input: &SourceLabelHostScenario) -> Result<Observation, Error> {
    let kind = D2ShapeKind::from_type_name(&input.shape).ok_or(Error::InvalidGraph)?;
    let base = LayoutGraph::translate(&Graph {
        direction: None,
        nodes: vec![Node {
            id: "host".to_owned(),
            parent_id: None,
            direction: None,
            is_group: input.is_container,
            shape: "rect".to_owned(),
            width: input.body.width,
            height: input.body.height,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        }],
        edges: Vec::new(),
    })?;
    let mut arena = GraphArena::from_layout_graph(base);
    arena.ordered_graph.nodes[0].width = input.body.width;
    arena.ordered_graph.nodes[0].height = input.body.height;
    arena.node_state[0].top_left = Some(Point {
        x: input.body.x,
        y: input.body.y,
    });
    arena.node_state[0].source_shape = Some(kind);
    let host = arena.source_label_host(0)?;
    let bits = |rect: Box| {
        [rect.x, rect.y, rect.width, rect.height].map(|value| format!("{:016x}", value.to_bits()))
    };
    Ok(Observation {
        inner: bits(host.inner),
        captions: (0..=36)
            .map(|position| bits(host.caption_box(position, input.caption)))
            .collect(),
        icons: (0..=36)
            .map(|position| bits(host.icon_box(position)))
            .collect(),
        tranches: preferences::label_position_tranches(kind, input.is_container),
        tiers: (0..=36)
            .map(|position| preferences::label_position_tier(kind, position))
            .collect(),
    })
}
