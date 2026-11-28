// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/model.go and internal/layoutgraph/node.go.

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::labeling::PADDING;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::ovg_seed::D2ShapeKind;

mod arena;
mod loops;
pub use loops::LoopScenario;

pub(super) fn apply_to_view(
    state: &mut crate::layout_graph::source_views::GraphArena,
    view: crate::layout_graph::source_views::ViewId,
) {
    loops::apply_to_view(state, view);
    arena::apply_to_view(state, view);
}

const INSIDE_TOP_CENTER: i8 = 14;
const INSIDE_MIDDLE_CENTER: i8 = 17;
const INSIDE_BOTTOM_CENTER: i8 = 20;
const OUTSIDE_TOP_CENTER: i8 = 2;
const OUTSIDE_TOP_RIGHT: i8 = 3;
const OUTSIDE_BOTTOM_CENTER: i8 = 11;
const MAX_ICON_SIZE: f64 = 64.0;
const DEFAULT_ICON_SIZE: f64 = 32.0;

/// Positions use the discriminants from D2's `lib/label`. `None` means the
/// decoration is absent, and zero means the decoration exists without a position.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Decorations {
    pub label_position: Option<i8>,
    pub icon_position: Option<i8>,
    pub label_fixed: bool,
    pub icon_fixed: bool,
    /// Insets are in left, top, right, bottom order.
    pub margin: [f64; 4],
    pub padding: [f64; 4],
}

pub(crate) struct NodeContext {
    pub shape: D2ShapeKind,
    pub is_container: bool,
    pub only_child: bool,
    pub is_3d: bool,
    pub is_multiple: bool,
    pub dimensions: [f64; 2],
    pub label_size: Option<[f64; 2]>,
}

impl Decorations {
    pub(crate) fn initialize(&mut self, node: &NodeContext) {
        if self.icon_position.is_some_and(|position| position != 0) {
            self.icon_fixed = true;
        }
        if let Some(position) = self.label_position.as_mut() {
            if *position == 0 {
                *position = default_label_position(node.shape, node.is_container);
            } else {
                self.label_fixed = true;
            }
        }
    }

    pub(crate) fn update_spacing(&mut self, node: &NodeContext) {
        if self.label_fixed
            && let (Some(position), Some([width, height])) = (self.label_position, node.label_size)
            && let Some((spacing, side)) = self.spacing(position)
        {
            let extent = if side % 2 == 0 { width } else { height };
            spacing[side] = extent + 2.0 * PADDING;
        }

        if self.icon_fixed
            && node.shape != D2ShapeKind::Image
            && let Some(position) = self.icon_position
            && let Some((spacing, side)) = self.spacing(position)
        {
            let size = if (1..=12).contains(&position) && node.only_child {
                let side = go_min(node.dimensions[0], node.dimensions[1]);
                go_min(
                    go_min(side, go_max(DEFAULT_ICON_SIZE, 0.5 * side)),
                    MAX_ICON_SIZE,
                )
                .ceil()
            } else {
                MAX_ICON_SIZE
            };
            spacing[side] = go_max(spacing[side], size + 2.0 * PADDING);
        }

        let [right, top] = modifier_extent(node.shape, node.is_3d, node.is_multiple);
        if right != 0.0 || top != 0.0 {
            self.margin[1] += top;
            self.margin[2] += right;
        }
    }

    fn spacing(&mut self, position: i8) -> Option<(&mut [f64; 4], usize)> {
        match position {
            1..=3 => Some((&mut self.margin, 1)),
            4..=6 => Some((&mut self.margin, 0)),
            7..=9 => Some((&mut self.margin, 2)),
            10..=12 => Some((&mut self.margin, 3)),
            13..=15 => Some((&mut self.padding, 1)),
            16 => Some((&mut self.padding, 0)),
            18 => Some((&mut self.padding, 2)),
            19..=21 => Some((&mut self.padding, 3)),
            _ => None,
        }
    }
}

fn measured_shape_kind(shape: crate::layout_graph::Shape) -> D2ShapeKind {
    use crate::layout_graph::Shape;
    match shape {
        Shape::Square => D2ShapeKind::Square,
        Shape::Diamond => D2ShapeKind::Diamond,
        Shape::Circle => D2ShapeKind::Circle,
        Shape::Oval => D2ShapeKind::Oval,
        Shape::Cylinder => D2ShapeKind::Cylinder,
        Shape::Hexagon => D2ShapeKind::Hexagon,
        Shape::Table => D2ShapeKind::Table,
    }
}

fn modifier_extent(shape: D2ShapeKind, is_3d: bool, is_multiple: bool) -> [f64; 2] {
    if is_3d {
        [
            15.0,
            if shape == D2ShapeKind::Hexagon {
                7.0
            } else {
                15.0
            },
        ]
    } else if is_multiple {
        [10.0, 10.0]
    } else {
        [0.0, 0.0]
    }
}

fn default_label_position(shape: D2ShapeKind, is_container: bool) -> i8 {
    use D2ShapeKind::*;
    if !is_container {
        return match shape {
            Image => OUTSIDE_TOP_CENTER,
            Person => OUTSIDE_BOTTOM_CENTER,
            _ => INSIDE_MIDDLE_CENTER,
        };
    }
    match shape {
        Square | RealSquare | Document | Queue | Package | Callout | StoredData | Cloud | Table
        | Class | Text | Code => INSIDE_TOP_CENTER,
        Cylinder | Oval | Circle | Hexagon | Image => OUTSIDE_TOP_CENTER,
        Parallelogram => OUTSIDE_TOP_RIGHT,
        Page => INSIDE_BOTTOM_CENTER,
        Person => OUTSIDE_BOTTOM_CENTER,
        Step | C4Person | Diamond => INSIDE_MIDDLE_CENTER,
    }
}

/// A before-state observed directly in the pinned Go Prepare stage.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecorationScenario {
    shape: String,
    is_container: bool,
    only_child: bool,
    is_3d: bool,
    is_multiple: bool,
    dimensions: [f64; 2],
    label_size: Option<[f64; 2]>,
    decorations: Decorations,
}

impl DecorationScenario {
    pub(super) fn run(self) -> Result<impl Serialize, Error> {
        let context = NodeContext {
            shape: D2ShapeKind::from_type_name(&self.shape).ok_or(Error::InvalidGraph)?,
            is_container: self.is_container,
            only_child: self.only_child,
            is_3d: self.is_3d,
            is_multiple: self.is_multiple,
            dimensions: self.dimensions,
            label_size: self.label_size,
        };
        let mut decorations = self.decorations;
        decorations.initialize(&context);
        decorations.update_spacing(&context);
        Ok(decorations)
    }
}
