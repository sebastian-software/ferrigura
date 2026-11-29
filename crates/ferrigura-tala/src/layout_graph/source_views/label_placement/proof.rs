// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::labeling::MAX_WORK;
use crate::layout_graph::{
    Label,
    source_trees::{TreePreprocessInput, source_fixture},
    source_views::{EdgeEndpointLabels, EdgeLabelState},
};
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::D2ShapeKind;
use crate::route_output::Anchor;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePlaceLabelScenario {
    graph: TreePreprocessInput,
    nodes: Vec<NodeLabels>,
    edges: Vec<EdgeLabels>,
    limit: Option<i64>,
    #[serde(default)]
    cancel_at: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeLabels {
    shape: String,
    invisible: bool,
    caption: Option<(i8, [f64; 2], bool)>,
    icon: Option<(i8, bool)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgeLabels {
    caption: Option<RawCaption>,
    fixed: bool,
    reversed: bool,
    stroke: Option<i32>,
    terminals: [Option<[f64; 2]>; 2],
}

#[derive(Clone, Copy, Deserialize)]
struct RawCaption {
    anchor: Option<Anchor>,
    percentage: f64,
    width: f64,
    height: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    used: Option<i64>,
    polls: usize,
    nodes: Vec<[Option<i8>; 2]>,
    edges: Vec<Option<(Option<Anchor>, String)>>,
    obstacles: Option<Vec<[String; 4]>>,
}

/// Observes the source PlaceLabels caption reservation and node-placement pass.
///
/// # Errors
/// Returns an error for an invalid graph fixture.
pub fn source_place_label_checkpoints(
    inputs: Vec<SourcePlaceLabelScenario>,
) -> Result<serde_json::Value, Error> {
    let results = inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()?;
    serde_json::to_value(results).map_err(|_| Error::InvalidGraph)
}

fn observe(input: SourcePlaceLabelScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    if input.nodes.len() != arena.ordered_graph.nodes.len()
        || input.edges.len() != arena.ordered_graph.edges.len()
    {
        return Err(Error::InvalidGraph);
    }
    for (slot, decorations) in input.nodes.into_iter().enumerate() {
        let node = &mut arena.ordered_graph.nodes[slot];
        node.label = decorations.caption.map(|(_, [width, height], _)| Label {
            text: "node".to_owned(),
            width,
            height,
        });
        node.packing_decoration.label_position_fixed =
            decorations.caption.is_some_and(|(_, _, fixed)| fixed);
        node.packing_decoration.icon_position_fixed =
            decorations.icon.is_some_and(|(_, fixed)| fixed);
        let shape = D2ShapeKind::from_type_name(&decorations.shape).ok_or(Error::InvalidGraph)?;
        arena.node_state[slot].source_shape = Some(shape);
        arena.node_state[slot].invisible = decorations.invisible;
        arena.set_decoration_positions(
            slot,
            decorations.caption.map(|(position, _, _)| position),
            decorations.icon.map(|(position, _)| position),
        );
    }
    for (slot, decorations) in input.edges.into_iter().enumerate() {
        let edge = &mut arena.ordered_graph.edges[slot];
        edge.reversed_for_layout = decorations.reversed;
        if let Some(label) = decorations.caption {
            edge.label = Some(Label {
                text: "edge".to_owned(),
                width: label.width,
                height: label.height,
            });
        }
        if let Some(label) = decorations.caption {
            arena.edge_labels.insert(
                slot,
                EdgeLabelState {
                    anchor: label.anchor,
                    percentage: label.percentage,
                    fixed: decorations.fixed,
                },
            );
        }
        arena.edge_endpoint_labels.insert(
            slot,
            EdgeEndpointLabels {
                size: decorations.terminals,
                text_bytes: [0; 2],
                stroke_width: decorations.stroke,
            },
        );
    }
    let polls = Cell::new(0);
    let check = || {
        let count = polls.get() + 1;
        polls.set(count);
        (input.cancel_at > 0 && count >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&check);
    let mut used = None;
    let mut obstacles = None;
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let stage = (|| {
        arena.validate_source_positioned_selection(view, &[], STAGE, cancellation)?;
        let mut work = LabelWork::for_stage(cancellation, STAGE, input.limit.unwrap_or(MAX_WORK))?;
        let result = LabelPlacement {
            arena: &arena,
            view,
        }
        .node_label_plan(&mut work);
        used = Some(work.used());
        let result = result?;
        for (slot, update) in result.updates {
            let caption = update.caption.or_else(|| arena.label_position(slot));
            let icon = update.icon.or_else(|| arena.icon_position(slot));
            arena.set_decoration_positions(slot, caption, icon);
        }
        obstacles = Some(
            result
                .placed
                .into_iter()
                .map(|body| [body.x, body.y, body.width, body.height].map(bits))
                .collect(),
        );
        Ok(())
    })();
    let status = match stage {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(_) => "invalid",
    };
    Ok(Observation {
        status,
        used,
        polls: polls.get(),
        obstacles,
        nodes: (0..arena.node_state.len())
            .map(|slot| [arena.label_position(slot), arena.icon_position(slot)])
            .collect(),
        edges: (0..arena.ordered_graph.edges.len())
            .map(|slot| {
                arena
                    .edge_labels
                    .get(&slot)
                    .map(|label| (label.anchor, bits(label.percentage)))
            })
            .collect(),
    })
}
