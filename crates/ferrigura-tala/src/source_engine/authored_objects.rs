// SPDX-License-Identifier: MPL-2.0
// Observes the D2 adapter through the native arena and seed entry point.

use serde::{Deserialize, Serialize};

use super::SourceStartup;
use crate::{
    Error, Graph, Point,
    layout_graph::{
        AuthoredObjectConstraints, AuthoredObjectError, LayoutGraph, source_views::GraphArena,
    },
    limits::Cancellation,
};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceObjectAdapterScenario {
    graph: Graph,
    objects: Vec<AuthoredObjectConstraints>,
    seed: Option<i64>,
    #[serde(default)]
    positioned: bool,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ObjectAdapterResult {
    error: Option<AuthoredObjectError>,
    objects: Vec<ObjectState>,
    positions: Vec<Point>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct ObjectState {
    near: Vec<usize>,
    fixed: Option<Point>,
    desired: [Option<f64>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    geometry: Option<ObjectGeometry>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ObjectGeometry {
    r#box: [f64; 2],
    top_left: Option<Point>,
    font_size: Option<i32>,
    columns: usize,
    invisible: bool,
}

/// Replays non-geometric authored object constraints against ordered arena slots.
/// # Errors
/// Returns a measured graph or downstream seed execution error.
pub fn source_object_adapter_checkpoints(
    inputs: Vec<SourceObjectAdapterScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceObjectAdapterScenario) -> Result<ObjectAdapterResult, Error> {
    let graph = LayoutGraph::translate(&input.graph)?;
    let mut arena = GraphArena::from_layout_graph(graph);
    let result =
        arena.apply_source_object_constraints(&input.objects, input.positioned, Cancellation::None);
    if let Err(error) = result {
        return Ok(ObjectAdapterResult {
            error: Some(error),
            objects: Vec::new(),
            positions: Vec::new(),
        });
    }

    let nodes = &arena.ordered_graph.nodes;
    let mut slots: Vec<_> = (0..nodes.len()).collect();
    slots.sort_unstable_by_key(|&slot| nodes[slot].input_index);
    let objects = slots
        .iter()
        .map(|&slot| {
            let node = &nodes[slot];
            let mut near: Vec<_> = arena.node_state[slot]
                .nears
                .iter()
                .map(|&peer| nodes[peer].input_index)
                .collect();
            near.sort_unstable();
            ObjectState {
                near,
                fixed: node.fixed_top_left,
                desired: [node.desired_width, node.desired_height],
                geometry: input.objects[node.input_index].geometry.as_ref().map(|_| {
                    let state = &arena.node_state[slot];
                    ObjectGeometry {
                        r#box: [node.width, node.height],
                        top_left: state.top_left,
                        font_size: state.font_size,
                        columns: state.table_columns,
                        invisible: state.invisible,
                    }
                }),
            }
        })
        .collect();

    let positions = if let Some(seed) = input.seed {
        let state = SourceStartup::run_seed(&arena, seed, None, Cancellation::None, false)?;
        slots
            .into_iter()
            .map(|slot| {
                state.arena.node_state[slot]
                    .top_left
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    Ok(ObjectAdapterResult {
        error: None,
        objects,
        positions,
    })
}
