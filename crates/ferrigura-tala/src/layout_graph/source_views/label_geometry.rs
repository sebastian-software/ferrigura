// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node.go and lib/label/label.go.

use super::{GraphArena, cluster_optimization::source_mul_add, decorations::outside_position};
use crate::labeling::PADDING;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::ovg_seed::D2ShapeKind;
use crate::quality::Box;
use crate::{Error, Point};

pub(super) mod preferences;
pub(super) mod proof;

impl GraphArena {
    pub(crate) fn source_label_host(&self, slot: usize) -> Result<LabelHost, Error> {
        let node = &self.ordered_graph.nodes[slot];
        let Point { x, y } = self.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
        let outer = Box {
            x,
            y,
            width: node.width,
            height: node.height,
        };
        Ok(LabelHost::new(self.source_shape_kind(slot), outer))
    }
}

pub(crate) struct LabelHost {
    pub(crate) outer: Box,
    pub(crate) inner: Box,
}

impl LabelHost {
    pub(crate) fn new(shape: D2ShapeKind, outer: Box) -> Self {
        Self {
            outer,
            inner: shape.label_inner_box(outer),
        }
    }

    pub(crate) fn icon_box(&self, position: i8) -> Box {
        let shortest = go_min(self.outer.width, self.outer.height);
        let half = shortest * 0.5;
        let size = if position == 17 {
            half
        } else {
            go_min(shortest, go_max(32.0, half))
        };
        let mut size = go_min(size, super::MAX_ICON_SIZE);
        if !outside_position(position) {
            size = go_min(go_max(0.0, self.inner.width - 2.0 * PADDING), size);
            size = go_min(go_max(0.0, self.inner.height - 2.0 * PADDING), size);
        }
        self.caption_box(position, [size, size])
    }

    pub(crate) fn caption_box(&self, position: i8, [width, height]: [f64; 2]) -> Box {
        let host = if outside_position(position) {
            self.outer
        } else {
            self.inner
        };
        let (mut x, mut y) = (host.x, host.y);
        let center_x = || source_mul_add(host.width, 0.5, x) - width / 2.0;
        let center_y = || source_mul_add(host.height, 0.5, y) - height / 2.0;
        let right = || x + (host.width - width - PADDING);
        let bottom = || y + (host.height - height - PADDING);
        x = match position {
            1 => x - PADDING,
            2 | 11 | 14 | 17 | 20 | 23 | 32 => center_x(),
            3 | 12 | 15 | 18 | 21 | 24 | 33 => right(),
            4..=6 => x - (PADDING + width),
            7..=9 => x + (host.width + PADDING),
            10 | 13 | 16 | 19 | 22 | 31 => x + PADDING,
            25..=27 => x - width / 2.0,
            28..=30 => x + (host.width - width / 2.0),
            _ => x,
        };
        y = match position {
            1..=3 => y - (PADDING + height),
            4 | 7 | 13..=15 | 25 | 28 => y + PADDING,
            5 | 8 | 16..=18 | 26 | 29 => center_y(),
            6 | 9 | 19..=21 | 27 | 30 => bottom(),
            10..=12 => y + (host.height + PADDING),
            22..=24 => y - height / 2.0,
            31..=33 => y + (host.height - height / 2.0),
            _ => y,
        };
        Box {
            x,
            y,
            width,
            height,
        }
    }
}
