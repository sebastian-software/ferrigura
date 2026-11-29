// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{HandoffSource, consider_handoffs};
use crate::layout_graph::{
    LayoutGraph,
    source_views::{EdgeEndpointLabels, GraphArena, SequenceEdgeFacts},
};
use crate::limits::Cancellation;
use crate::quality::LayoutScore;
use crate::seed_selection::SeedPlan;
use crate::source_engine::ordinary_seed::run_local_seeds;
use crate::{Error, Graph, Options, Point};

#[derive(Deserialize)]
#[serde(untagged)]
pub enum SourceHandoffScenario {
    Measured(Graph),
    Replay(Box<Replay>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replay {
    authored: HandoffSource,
    original: Snapshot,
    incumbent: Option<Snapshot>,
    #[serde(default)]
    direct: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    graph: LayoutGraph,
    nodes: Vec<NodeState>,
    edges: Vec<EdgeState>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeState {
    point: Option<Point>,
    position: Option<i8>,
    fixed_caption: bool,
    invisible: bool,
    unset_shape: bool,
    font: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgeState {
    points: Option<Vec<Point>>,
    invisible: bool,
    arrows: [String; 2],
    endpoint_labels: [Option<[f64; 2]>; 2],
}

impl Snapshot {
    fn arena(self) -> Result<GraphArena, Error> {
        if self.nodes.len() != self.graph.nodes.len() || self.edges.len() != self.graph.edges.len()
        {
            return Err(Error::InvalidGraph);
        }
        let mut arena = GraphArena::from_layout_graph(self.graph);
        for (slot, record) in self.nodes.into_iter().enumerate() {
            let node = &mut arena.node_state[slot];
            node.top_left = record.point;
            node.invisible = record.invisible;
            node.source_shape_is_unset = record.unset_shape;
            node.font_size = record.font;
            arena.ordered_graph.nodes[slot]
                .packing_decoration
                .label_position_fixed = record.fixed_caption;
            arena.set_decoration_positions(slot, record.position, None);
        }
        for (slot, record) in self.edges.into_iter().enumerate() {
            if let Some(points) = record.points {
                arena.edge_routes.insert(slot, points);
            }
            if record.invisible {
                arena.sequence_edge_facts.insert(
                    slot,
                    SequenceEdgeFacts {
                        invisible: true,
                        ..Default::default()
                    },
                );
            }
            arena.edge_arrowheads.insert(slot, record.arrows);
            if record.endpoint_labels.iter().any(Option::is_some) {
                arena.edge_endpoint_labels.insert(
                    slot,
                    EdgeEndpointLabels {
                        size: record.endpoint_labels,
                        ..Default::default()
                    },
                );
            }
        }
        Ok(arena)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    supported: bool,
    direct: Option<Drawing>,
    accepted: bool,
    score: Option<[String; 2]>,
    layout: Option<Drawing>,
}

#[derive(Serialize)]
struct Drawing {
    nodes: Vec<(i64, [String; 4], Option<i8>)>,
    edges: Vec<(i64, Vec<[String; 2]>)>,
}

fn drawing(arena: &GraphArena) -> Result<Drawing, Error> {
    let view = arena.view(arena.root());
    let mut nodes = view
        .nodes
        .iter()
        .map(|&slot| {
            let node = &arena.ordered_graph.nodes[slot];
            let Point { x, y } = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
            Ok((
                node.id,
                [x, y, node.width, node.height].map(bits),
                arena.label_position(slot),
            ))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let mut edges = view
        .edges
        .iter()
        .map(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            let points = arena.edge_routes.get(&slot).ok_or(Error::InvalidGraph)?;
            Ok((
                edge.id,
                points.iter().map(|p| [bits(p.x), bits(p.y)]).collect(),
            ))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    nodes.sort_unstable_by_key(|record| record.0);
    edges.sort_unstable_by_key(|record| record.0);
    Ok(Drawing { nodes, edges })
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn score(value: LayoutScore) -> [String; 2] {
    [bits(value.penalty), bits(value.area)]
}

/// Observes handoff eligibility, isolated layout, and seed result from real source graphs.
///
/// # Errors
/// Returns an error for a malformed graph or if the ordinary seed cannot be evaluated.
pub fn source_handoff_checkpoint(
    inputs: Vec<SourceHandoffScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceHandoffScenario) -> Result<Receipt, Error> {
    let (authored, original, incumbent, direct) = match input {
        SourceHandoffScenario::Measured(graph) => {
            let original = GraphArena::from_layout_graph(LayoutGraph::translate(&graph)?);
            let authored = HandoffSource::measured(&original);
            let plan =
                SeedPlan::from_options(None, &Options::default()).map_err(Error::InvalidOptions)?;
            let result = run_local_seeds(&original, &plan, || false, |_, _| {})?;
            (
                authored,
                original,
                Some(result.result.candidate.workspace.arena),
                false,
            )
        }
        SourceHandoffScenario::Replay(input) => (
            input.authored,
            input.original.arena()?,
            input.incumbent.map(Snapshot::arena).transpose()?,
            input.direct,
        ),
    };
    let supported = authored.supports();
    let mut direct_drawing = None;
    if direct {
        let mut direct = original
            .clone_source_view(original.root(), Some(Cancellation::None))
            .map_err(|error| error.into_layout_error())?;
        let view = direct.root();
        if direct.place_source_handoffs(view, &Default::default(), Cancellation::None)? {
            direct_drawing = Some(drawing(&direct)?);
        }
    }
    let candidate = match incumbent {
        Some(incumbent) => consider_handoffs(&original, &incumbent, &authored, Cancellation::None)?,
        None => None,
    };
    Ok(Receipt {
        supported,
        direct: direct_drawing,
        accepted: candidate.is_some(),
        score: candidate
            .as_ref()
            .map(|candidate| score(candidate.result.score)),
        layout: candidate
            .as_ref()
            .map(|candidate| drawing(&candidate.arena))
            .transpose()?,
    })
}
