// SPDX-License-Identifier: MPL-2.0
// Observes the measured D2 Step adapter and the native pipeline it supplies.

use serde::{Deserialize, Serialize};

use super::{SourceStartup, pipeline::Stage, stages_through};
use crate::layout_graph::Appearance;
use crate::layout_graph::{
    LayoutGraph,
    source_sequences::StepPaint,
    source_views::{
        AuthoredStepEdge, AuthoredStepNode, EdgeEndpointLabels, EdgeRouteMetadata, GraphArena,
        SourcePolishAuthored, StepTheme,
    },
};
use crate::limits::Cancellation;
use crate::ovg_seed::D2ShapeKind;
use crate::{Error, Point};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStepGroupingScenario {
    graph: LayoutGraph,
    placements: Vec<NodePresentation>,
    connectors: Vec<EdgePresentation>,
    theme: StepTheme,
    seed: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodePresentation {
    authored: AuthoredStepNode,
    shape: String,
    caption: Option<i8>,
    icon: Option<i8>,
    font: Option<i32>,
    force_hierarchy: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgePresentation {
    authored: AuthoredStepEdge,
    arrows: [String; 2],
    appearances: Appearance,
    caption_has_fill: bool,
    endpoint_size: [Option<[f64; 2]>; 2],
    endpoint_text: [Option<String>; 2],
    columns: [Option<usize>; 2],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    translated: Translation,
    prescaled: StageGeometry,
    grouped: StageGeometry,
    completion: Option<StageGeometry>,
    completion_error: Option<String>,
    consumed: Vec<String>,
}

#[derive(Serialize)]
struct Translation {
    nodes: Vec<TranslatedNode>,
    edges: Vec<TranslatedEdge>,
}

#[derive(Serialize)]
struct TranslatedNode {
    id: String,
    invisible: bool,
    paint: Option<StepPaint>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranslatedEdge {
    id: String,
    keep_explicit: bool,
    invisible: bool,
    styled: bool,
    minimum: [String; 2],
}

#[derive(Serialize)]
struct StageGeometry {
    nodes: Vec<NodeRow>,
    edges: Vec<EdgeRow>,
    sequences: Vec<(String, Vec<String>)>,
}

#[derive(Serialize)]
struct NodeRow {
    id: String,
    point: Option<[String; 2]>,
    dimensions: [String; 2],
    caption: Option<i8>,
    icon: Option<i8>,
    font: Option<i32>,
}

#[derive(Serialize)]
struct EdgeRow {
    id: String,
    endpoints: [String; 2],
    points: Vec<[String; 2]>,
    label: Option<String>,
}

impl SourceStepGroupingScenario {
    fn prepare(self) -> Result<GraphArena, Error> {
        if self.placements.len() != self.graph.nodes.len()
            || self.connectors.len() != self.graph.edges.len()
        {
            return Err(Error::InvalidGraph);
        }
        let mut arena = GraphArena::from_layout_graph(self.graph);
        let view = arena.root();
        let mut nodes = Vec::new();
        for (slot, presentation) in self.placements.into_iter().enumerate() {
            let state = &mut arena.node_state[slot];
            state.source_shape = D2ShapeKind::from_type_name(&presentation.shape);
            state.source_shape_is_unset = presentation.shape.is_empty();
            state.font_size = presentation.font;
            state.force_hierarchy = presentation.force_hierarchy;
            arena.set_decoration_positions(slot, presentation.caption, presentation.icon);
            nodes.push((slot, presentation.authored));
        }
        let mut edges = Vec::new();
        for (slot, connector) in self.connectors.into_iter().enumerate() {
            let endpoint = EdgeEndpointLabels::from_authored(
                connector.endpoint_size,
                connector
                    .appearances
                    .stroke_width
                    .as_ref()
                    .and_then(|width| width.parse().ok()),
                connector
                    .endpoint_text
                    .each_ref()
                    .map(|text| text.as_deref()),
            );
            if connector.endpoint_size.iter().any(Option::is_some)
                || endpoint.stroke_width.is_some()
            {
                arena.edge_endpoint_labels.insert(slot, endpoint);
            }
            if connector.columns.iter().any(Option::is_some) {
                arena.edge_columns.insert(slot, connector.columns);
            }
            arena.edge_arrowheads.insert(slot, connector.arrows);
            arena.edge_route_metadata.insert(
                slot,
                EdgeRouteMetadata {
                    appearance: connector.appearances,
                    endpoint_text: connector.endpoint_text,
                    label_has_fill: connector.caption_has_fill,
                },
            );
            edges.push((slot, connector.authored));
        }
        arena.apply_source_step_metadata(view, &nodes, &edges, self.theme, Cancellation::None)?;
        Ok(arena)
    }
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn point_bits(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}

fn translation(arena: &GraphArena) -> Translation {
    let graph = arena.view(arena.root());
    Translation {
        nodes: graph
            .nodes
            .iter()
            .map(|&slot| {
                let properties = &arena.node_state[slot];
                TranslatedNode {
                    id: arena.ordered_graph.nodes[slot].id.to_string(),
                    invisible: properties.invisible,
                    paint: properties.step_paint,
                }
            })
            .collect(),
        edges: graph
            .edges
            .iter()
            .map(|&slot| {
                let facts = arena.sequence_edge_facts[&slot];
                let edge = &arena.ordered_graph.edges[slot];
                TranslatedEdge {
                    id: edge.id.to_string(),
                    keep_explicit: facts.keep_explicit,
                    invisible: facts.invisible,
                    styled: facts.styled,
                    minimum: [edge.min_width, edge.min_height].map(bits),
                }
            })
            .collect(),
    }
}

fn stage_geometry(arena: &GraphArena) -> StageGeometry {
    let root = arena.root();
    let graph = arena.view(root);
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    let nodes = graph
        .nodes
        .iter()
        .map(|&slot| {
            let node = &arena.ordered_graph.nodes[slot];
            let state = &arena.node_state[slot];
            NodeRow {
                id: node.id.to_string(),
                point: state.top_left.map(point_bits),
                dimensions: [node.width, node.height].map(bits),
                caption: arena.label_position(slot),
                icon: arena.icon_position(slot),
                font: state.font_size,
            }
        })
        .collect();
    let edges = graph
        .edges
        .iter()
        .map(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            let points = arena
                .edge_routes
                .get(&slot)
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .copied()
                .map(point_bits)
                .collect();
            EdgeRow {
                id: edge.id.to_string(),
                endpoints: [id(edge.from), id(edge.to)].map(|id| id.to_string()),
                points,
                label: edge.label.as_ref().map(|label| label.text.clone()),
            }
        })
        .collect();
    let mut sequences = arena
        .sequences(root)
        .iter()
        .map(|(&vessel, sequence)| {
            (
                id(vessel),
                arena.sequence_records[sequence.0]
                    .nodes
                    .iter()
                    .map(|&slot| id(slot).to_string())
                    .collect(),
            )
        })
        .collect::<Vec<_>>();
    sequences.sort_unstable_by_key(|record| record.0);
    StageGeometry {
        nodes,
        edges,
        sequences: sequences
            .into_iter()
            .map(|(id, members)| (id.to_string(), members))
            .collect(),
    }
}

/// Observes the exact adapter, Prescale, AddSequences and seed completion.
/// # Errors
/// Rejects a malformed input or failed startup stage.
pub fn source_step_grouping_checkpoint(
    inputs: Vec<SourceStepGroupingScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceStepGroupingScenario) -> Result<Observation, Error> {
    let seed = input.seed;
    let original = input.prepare()?;
    let translated = translation(&original);
    let prescaled = SourceStartup::run_seed(
        &original,
        seed,
        Some(stages_through(Stage::Prescale)?),
        Cancellation::None,
        false,
    )?;
    let grouped = SourceStartup::run_seed(
        &original,
        seed,
        Some(stages_through(Stage::PreprocessSequences)?),
        Cancellation::None,
        false,
    )?;
    let full = SourceStartup::run_seed(&original, seed, None, Cancellation::None, false).and_then(
        |mut workspace| {
            let score = workspace
                .arena
                .evaluate_source_seed_result(&original, Cancellation::None)?;
            let authored = SourcePolishAuthored::from_measured(&original);
            workspace
                .arena
                .clear_source_step_connector_decorations(workspace.arena.root(), &authored);
            let mut consumed: Vec<_> = score.consumed_sequence_edges.into_iter().collect();
            consumed.sort_unstable();
            let consumed = consumed.into_iter().map(|id| id.to_string()).collect();
            Ok((stage_geometry(&workspace.arena), consumed))
        },
    );
    let (completion, consumed, completion_error) = match full {
        Ok((geometry, consumed)) => (Some(geometry), consumed, None),
        Err(error) => (None, Vec::new(), Some(error.to_string())),
    };
    Ok(Observation {
        translated,
        prescaled: stage_geometry(&prescaled.arena),
        grouped: stage_geometry(&grouped.arena),
        completion,
        completion_error,
        consumed,
    })
}
