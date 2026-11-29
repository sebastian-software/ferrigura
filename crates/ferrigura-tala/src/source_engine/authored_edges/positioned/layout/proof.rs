// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/transaction_test.go.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::AuthoredPositionedGraph;
use crate::layout_graph::{AuthoredEdge, AuthoredObjectState, AuthoredRouteState};
use crate::{Error, Options};

#[cfg(test)]
mod canvas_captions;
#[cfg(test)]
mod compound_decoration;
#[cfg(test)]
mod decoration_geometry;
#[cfg(test)]
mod direction_agreement;
#[cfg(test)]
mod disconnected_tables;
#[cfg(test)]
mod hierarchy_geometry;
#[cfg(test)]
mod labeled_lanes;
#[cfg(test)]
mod leaf_captions;
#[cfg(test)]
mod loop_clearance;
#[cfg(test)]
mod narrow_step_export;
#[cfg(test)]
mod nested_sketch;
#[cfg(test)]
mod ordinary_routes;
#[cfg(test)]
mod peer_ring;
#[cfg(test)]
mod pinned_hexagons;
#[cfg(test)]
mod reciprocal_ends;
#[cfg(test)]
mod reroute_labels;
#[cfg(test)]
mod seed_lifecycle;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tree_captions;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthoredLayoutScenario {
    input: AuthoredPositionedGraph,
    graph_seeds: Option<Value>,
    seeds: Option<Vec<i64>>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthoredLayoutObservation {
    objects: Vec<AuthoredObjectState>,
    edges: Vec<AuthoredRouteState>,
    edge_label_sizes: Vec<[i64; 2]>,
    edge_order: Option<Vec<Option<usize>>>,
    preserved_objects: Vec<bool>,
    preserved_edges: Vec<bool>,
    strokes: Vec<Option<String>>,
    preserved_strokes: Vec<bool>,
    preserved_fonts: Vec<bool>,
}

/// Observes a native whole-layout transaction on typed authored storage.
///
/// # Errors
/// Returns input validation, native layout, or projection errors.
pub fn source_authored_layout_checkpoints(
    input: Vec<AuthoredLayoutScenario>,
) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(mut scenario: AuthoredLayoutScenario) -> Result<AuthoredLayoutObservation, Error> {
    let objects: Vec<_> = scenario
        .input
        .objects
        .iter()
        .map(std::ptr::from_ref)
        .collect();
    let fonts: Vec<_> = scenario
        .input
        .objects
        .iter()
        .map(|object| {
            object
                .geometry
                .as_ref()
                .and_then(|obj| obj.font_scalar_identity())
        })
        .collect();
    let edges: Vec<_> = scenario
        .input
        .edges
        .iter()
        .map(std::ptr::from_ref)
        .collect();
    let strokes: Vec<_> = scenario
        .input
        .edges
        .iter()
        .map(AuthoredEdge::stroke_identity)
        .collect();
    scenario.input.layout(
        scenario.graph_seeds.as_ref(),
        &Options {
            seeds: scenario.seeds,
            ..Options::default()
        },
        || false,
    )?;
    let input = scenario.input;
    let edge_order = input.edge_order.clone();
    Ok(AuthoredLayoutObservation {
        objects: (0..input.objects.len())
            .map(|slot| input.object_layout(slot).ok_or(Error::InvalidGraph))
            .collect::<Result<_, _>>()?,
        edges: input
            .edges
            .iter()
            .map(AuthoredEdge::source_route_state)
            .collect(),
        edge_label_sizes: input
            .edges
            .iter()
            .map(AuthoredEdge::source_label_size)
            .collect(),
        edge_order,
        preserved_objects: input
            .objects
            .iter()
            .zip(objects)
            .map(|(object, original)| std::ptr::from_ref(object) == original)
            .collect(),
        preserved_edges: input
            .edges
            .iter()
            .zip(edges)
            .enumerate()
            .map(|(handle, (edge, original))| {
                input
                    .edge_order
                    .iter()
                    .flatten()
                    .any(|active| *active == Some(handle))
                    && std::ptr::from_ref(edge) == original
            })
            .collect(),
        strokes: input
            .edges
            .iter()
            .map(|edge| edge.stroke_scalar().map(str::to_owned))
            .collect(),
        preserved_strokes: input
            .edges
            .iter()
            .zip(strokes)
            .map(|(edge, original)| edge.stroke_identity() == original)
            .collect(),
        preserved_fonts: input
            .objects
            .iter()
            .zip(fonts)
            .map(|(object, original)| {
                object
                    .geometry
                    .as_ref()
                    .and_then(|obj| obj.font_scalar_identity())
                    == original
            })
            .collect(),
    })
}
