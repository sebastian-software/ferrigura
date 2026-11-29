// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go and internal/placement/stages.go.

use super::{GraphArena, ViewId};

pub(crate) mod proof;

const PLACEMENT_PADDING: f64 = 1_000.0;

impl GraphArena {
    pub(crate) fn source_rescale(&mut self, view: ViewId) {
        self.compute_cell_size(view);
        for index in 0..self.view(view).nodes.len() {
            let slot = self.view(view).nodes[index];
            let top_left = self.node_state[slot]
                .top_left
                .as_mut()
                .expect("Rescale follows completed node placement");
            top_left.x += PLACEMENT_PADDING;
            top_left.y += PLACEMENT_PADDING;
        }
    }
}

#[cfg(test)]
mod tests;
