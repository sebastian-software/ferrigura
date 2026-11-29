// SPDX-License-Identifier: MPL-2.0
// Live-Go checkpoint for measured graph fitting after Prepare.

use serde::{Deserialize, Serialize};

use super::ContainerPaddingScenario;
use crate::placement::bounding_box_values;
use crate::{Error, Point};

/// Prepared authored graph, current placements, and the packed contents view.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FitGraphScenario {
    fixture: ContainerPaddingScenario,
    frame: usize,
    contents: Vec<usize>,
    positions: Vec<Option<Point>>,
    loop_offsets: Vec<Option<[f64; 4]>>,
    padding: Option<[f64; 4]>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FitGraphObservation {
    failed: bool,
    bounds: Option<[String; 4]>,
    regular_bounds: Option<[String; 4]>,
    dimensions: [String; 2],
    frame_position: Option<[String; 2]>,
}

impl FitGraphScenario {
    fn run(self) -> Result<FitGraphObservation, Error> {
        let (mut arena, _) = self.fixture.into_measured()?;
        let source = arena.root();
        let count = arena.node_state.len();
        if self.frame >= count
            || self.contents.iter().any(|&slot| slot >= count)
            || self.positions.len() != count
            || self.loop_offsets.len() != count
        {
            return Err(Error::InvalidGraph);
        }
        for (state, position) in arena.node_state.iter_mut().zip(self.positions) {
            state.top_left = position;
        }
        super::super::preprocess::apply_to_view(&mut arena, source);
        for (state, loop_offsets) in arena.node_state.iter_mut().zip(self.loop_offsets) {
            state.loop_offsets = loop_offsets;
        }
        let contents = arena.new_view();
        arena.copy_entities_from(contents, source);
        arena.view_mut(contents).nodes = self.contents;
        let padding = self
            .padding
            .unwrap_or_else(|| arena.container_padding(source, Some(self.frame), false));
        let nodes = &arena.view(contents).nodes;
        let regular_bounds = bounding_box_values(nodes, |slot| arena.bounds_node(slot))
            .ok()
            .map(|(min, max)| [min.x, min.y, max.x, max.y].map(bits));
        let bounds = arena
            .frame_fit_bounds(self.frame, nodes)
            .ok()
            .map(|[min, max]| [min.x, min.y, max.x, max.y].map(bits));
        let failed = arena.fit_to_graph(self.frame, contents, padding).is_err();
        let frame = &arena.ordered_graph.nodes[self.frame];
        Ok(FitGraphObservation {
            failed,
            bounds,
            regular_bounds,
            dimensions: [frame.width, frame.height].map(bits),
            frame_position: arena.node_state[self.frame]
                .top_left
                .map(|point| [point.x, point.y].map(bits)),
        })
    }
}

fn bits(value: f64) -> String {
    let bits = if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        value.to_bits()
    };
    format!("{bits:016x}")
}

/// Captures the fitted body and its source bounds at the packed-view boundary.
/// # Errors
/// Rejects invalid fixture node references or incompatible measured fields.
pub fn fit_graph_checkpoints(input: Vec<FitGraphScenario>) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(FitGraphScenario::run)
        .collect::<Result<Vec<_>, _>>()
}
