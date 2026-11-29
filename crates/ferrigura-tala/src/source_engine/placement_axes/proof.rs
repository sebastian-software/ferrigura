// SPDX-License-Identifier: MPL-2.0

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Cancellation, Error, GraphArena, PlacementAxesTrial, SourceStartup, consider};
use crate::{
    Graph, Point, layout_graph::LayoutGraph, source_engine::projection::SourceLayoutBindings,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePlacementAxesScenario {
    graph: Graph,
    seed: i64,
    #[serde(default)]
    requested_size: Vec<[Option<f64>; 2]>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AxesObservation {
    incumbent: Drawing,
    designations: [bool; 2],
    plan: Option<Plan>,
    trial: Option<Drawing>,
    accepted: bool,
    result: Drawing,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    turn_sources: bool,
    distinct_directions: bool,
    lengths: BTreeMap<i64, String>,
}

impl From<&PlacementAxesTrial> for Plan {
    fn from(trial: &PlacementAxesTrial) -> Self {
        Self {
            turn_sources: trial.orientation.turn_sources,
            distinct_directions: trial.orientation.distinct_directions,
            lengths: trial
                .port_lengths
                .iter()
                .map(|(&node, &length)| (node, bits(length)))
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct Drawing {
    area: String,
    nodes: Vec<(i64, [String; 4])>,
    edges: Vec<(i64, Vec<[String; 2]>)>,
}

fn area(arena: &GraphArena) -> Result<f64, Error> {
    if arena.view(arena.root()).nodes.is_empty() {
        return Ok(0.0);
    }
    let [top, bottom] = arena.source_graph_bounds(arena.root(), false)?;
    Ok((top.x - bottom.x).abs() * (top.y - bottom.y).abs())
}

fn drawing(arena: &GraphArena, area: f64) -> Result<Drawing, Error> {
    let view = arena.view(arena.root());
    let mut nodes = view
        .nodes
        .iter()
        .map(|&slot| {
            let node = &arena.ordered_graph.nodes[slot];
            let Point { x, y } = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
            Ok((node.id, [x, y, node.width, node.height].map(bits)))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let mut edges = view
        .edges
        .iter()
        .map(|&slot| {
            let points = arena.edge_routes.get(&slot).ok_or(Error::InvalidGraph)?;
            Ok((
                arena.ordered_graph.edges[slot].id,
                points.iter().map(|p| [bits(p.x), bits(p.y)]).collect(),
            ))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    nodes.sort_unstable_by_key(|node| node.0);
    edges.sort_unstable_by_key(|edge| edge.0);
    Ok(Drawing {
        area: bits(area),
        nodes,
        edges,
    })
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

/// Compares optional selected-seed axes with pinned Go on measured layouts.
///
/// # Errors
/// Returns an input, placement, or serialization error.
pub fn source_placement_axes_checkpoints(
    inputs: Vec<SourcePlacementAxesScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourcePlacementAxesScenario) -> Result<AxesObservation, Error> {
    let mut translated = LayoutGraph::translate(&input.graph)?;
    if !input.requested_size.is_empty() {
        if input.requested_size.len() != input.graph.nodes.len() {
            return Err(Error::InvalidGraph);
        }
        for node in &mut translated.nodes {
            [node.desired_width, node.desired_height] = input.requested_size[node.input_index];
        }
    }
    let bindings = SourceLayoutBindings::new(&input.graph, &translated)?;
    let arena = GraphArena::from_layout_graph(translated);
    let cancellation = Cancellation::None;
    let incumbent = SourceStartup::run_seed(&arena, input.seed, None, cancellation, false)?;
    let incumbent_area = area(&incumbent.arena)?;
    let ordinary = drawing(&incumbent.arena, incumbent_area)?;
    let eligibility = incumbent.orientation.unwrap_or_default();
    let mut plan = None;
    let mut trial = None;
    let selected = consider(&incumbent, incumbent_area, cancellation, |axes| {
        plan = Some(Plan::from(&axes));
        let candidate = SourceStartup::run_seed_with_axes(
            &arena,
            axes.seed,
            None,
            cancellation,
            false,
            Some(&axes),
        )?;
        let root = candidate.arena.root();
        bindings.project(&candidate.arena, root, &Default::default(), cancellation)?;
        let area = area(&candidate.arena)?;
        trial = Some(drawing(&candidate.arena, area)?);
        Ok((candidate, (), area))
    })?;
    let accepted = selected.is_some();
    let result = selected
        .as_ref()
        .map_or(&incumbent, |(candidate, ())| candidate);
    Ok(AxesObservation {
        incumbent: ordinary,
        designations: [eligibility.source_eligible, eligibility.direction_eligible],
        plan,
        trial,
        accepted,
        result: drawing(&result.arena, area(&result.arena)?)?,
    })
}

#[cfg(test)]
mod port_clearance;
#[cfg(test)]
mod tests;
