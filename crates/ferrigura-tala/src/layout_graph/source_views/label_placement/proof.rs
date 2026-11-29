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
use crate::node_shape::D2ShapeKind;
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
    #[serde(default)]
    full: bool,
    #[serde(default)]
    routed: bool,
    #[serde(default)]
    clusters: Vec<(i64, Vec<i64>)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeLabels {
    shape: String,
    invisible: bool,
    caption: Option<(i8, [f64; 2], bool)>,
    icon: Option<(i8, bool)>,
    #[serde(default)]
    is_cluster_vessel: bool,
    #[serde(default)]
    loop_offsets: Option<[f64; 4]>,
    #[serde(default)]
    modifiers: [bool; 2],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgeLabels {
    caption: Option<RawCaption>,
    fixed: bool,
    reversed: bool,
    stroke: Option<i32>,
    terminals: [Option<[f64; 2]>; 2],
    #[serde(default)]
    invisible: bool,
    #[serde(default)]
    curve: bool,
    #[serde(default)]
    columns: [Option<usize>; 2],
    #[serde(default)]
    label_has_fill: bool,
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

impl SourcePlaceLabelScenario {
    pub(in crate::layout_graph::source_views) fn arena(self) -> Result<GraphArena, Error> {
        let mut arena = source_fixture(&self.graph)?;
        let view = arena.root();
        if self.nodes.len() != arena.ordered_graph.nodes.len()
            || self.edges.len() != arena.ordered_graph.edges.len()
        {
            return Err(Error::InvalidGraph);
        }
        for (slot, decorations) in self.nodes.into_iter().enumerate() {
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
            let shape =
                D2ShapeKind::from_type_name(&decorations.shape).ok_or(Error::InvalidGraph)?;
            arena.node_state[slot].source_shape = Some(shape);
            arena.node_state[slot].invisible = decorations.invisible;
            arena.node_state[slot].is_cluster_vessel = decorations.is_cluster_vessel;
            arena.node_state[slot].loop_offsets = decorations.loop_offsets;
            [
                node.packing_decoration.is_3d,
                node.packing_decoration.is_multiple,
            ] = decorations.modifiers;
            arena.set_decoration_positions(
                slot,
                decorations.caption.map(|(position, _, _)| position),
                decorations.icon.map(|(position, _)| position),
            );
        }
        for (slot, decorations) in self.edges.into_iter().enumerate() {
            let edge = &mut arena.ordered_graph.edges[slot];
            edge.reversed_for_layout = decorations.reversed;
            edge.is_curve = decorations.curve;
            if decorations.invisible {
                arena.sequence_edge_facts.entry(slot).or_default().invisible = true;
            }
            if decorations.columns.iter().any(Option::is_some) {
                arena.edge_columns.insert(slot, decorations.columns);
            }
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
            if decorations.label_has_fill {
                arena
                    .edge_route_metadata
                    .entry(slot)
                    .or_default()
                    .label_has_fill = true;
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
        for (vessel, members) in self.clusters {
            let slot = |id| {
                arena
                    .ordered_graph
                    .nodes
                    .iter()
                    .position(|node| node.id == id)
                    .ok_or(Error::InvalidGraph)
            };
            let vessel = slot(vessel)?;
            let members = members
                .into_iter()
                .map(slot)
                .collect::<Result<Vec<_>, _>>()?;
            let cluster = crate::layout_graph::source_views::ClusterId(arena.cluster_records.len());
            for &member in &members {
                arena.node_state[member].cluster = Some(cluster);
            }
            arena
                .cluster_records
                .push(crate::layout_graph::source_views::ClusterView {
                    vessel: Some(vessel),
                    owner: Some(view),
                    nodes: members.into(),
                    ..Default::default()
                });
            arena.clusters_mut(view).insert(vessel, cluster);
        }
        Ok(arena)
    }
}

fn observe(input: SourcePlaceLabelScenario) -> Result<Observation, Error> {
    let (cancel_at, full, limit, routed) = (input.cancel_at, input.full, input.limit, input.routed);
    let mut arena = input.arena()?;
    let view = arena.root();
    let polls = Cell::new(0);
    let check = || {
        let count = polls.get() + 1;
        polls.set(count);
        (cancel_at > 0 && count >= cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&check);
    let mut used = None;
    let mut preflight_polls = 0;
    let mut obstacles = None;
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let stage = if full {
        arena.source_place_labels_observed(
            view,
            cancellation,
            limit.unwrap_or(MAX_WORK),
            |boundary| match boundary {
                LabelBoundary::Preflight => preflight_polls = polls.get(),
                LabelBoundary::Work(work) => used = Some(work),
            },
        )
    } else {
        (|| {
            arena.validate_source_positioned_selection(view, &[], STAGE, cancellation)?;
            let mut work = LabelWork::for_stage(cancellation, STAGE, limit.unwrap_or(MAX_WORK))?;
            let mut transaction = LabelJournal::new(&mut arena, view);
            let result = nodes::place_nodes(transaction.arena, view, &mut work);
            used = Some(work.used());
            obstacles = Some(
                result?
                    .into_iter()
                    .map(|body| [body.x, body.y, body.width, body.height].map(bits))
                    .collect(),
            );
            transaction.completed = true;
            Ok(())
        })()
    };
    let status = match stage {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(_) => "invalid",
    };
    Ok(Observation {
        status,
        used,
        polls: if routed {
            polls.get() - preflight_polls
        } else {
            polls.get()
        },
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
