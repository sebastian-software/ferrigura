// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/label/label.go.

use super::GraphArena;
use crate::labeling::{CaptionAlignment as Alignment, CaptionPosition as Position};
use crate::layout_graph::Shape;
use crate::ovg_seed::D2ShapeKind;
use crate::placement::BoundsNode;
use crate::routing::LoopExtents;

pub(crate) const MAX_ICON_SIZE: f64 = 64.0;
pub(crate) const INSIDE_MIDDLE_CENTER: i8 = 17;

impl GraphArena {
    pub(crate) fn bounds_node(&self, slot: usize) -> Option<BoundsNode> {
        let node = self.ordered_graph.nodes.get(slot)?;
        let state = &self.node_state[slot];
        let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
        let loops = LoopExtents {
            left,
            top,
            right,
            bottom,
        };
        let mut bounds = BoundsNode::from_layout(
            &self.ordered_graph,
            slot,
            state.top_left,
            [node.width, node.height],
            loops,
        )?;
        bounds.owner = self.owning_container(slot);
        bounds.only_child = bounds.decoration.icon_position_fixed
            && state.graph.is_some_and(|owner| {
                self.containers(owner)
                    .get(&bounds.owner)
                    .is_some_and(|nodes| nodes.len() == 1)
            });
        Some(bounds)
    }

    pub(crate) fn source_shape_kind(&self, node: usize) -> D2ShapeKind {
        self.node_state[node].source_shape.unwrap_or_else(|| {
            match self.ordered_graph.nodes[node].shape {
                Shape::Square if self.node_state[node].is_sequence_step => D2ShapeKind::Step,
                Shape::Square => D2ShapeKind::Square,
                Shape::Diamond => D2ShapeKind::Diamond,
                Shape::Circle => D2ShapeKind::Circle,
                Shape::Oval => D2ShapeKind::Oval,
                Shape::Cylinder => D2ShapeKind::Cylinder,
                Shape::Hexagon => D2ShapeKind::Hexagon,
                Shape::Table => D2ShapeKind::Table,
            }
        })
    }

    pub(crate) fn label_position(&self, node: usize) -> Option<i8> {
        let record = &self.ordered_graph.nodes[node];
        record.label.as_ref().map(|_| {
            self.node_state[node]
                .source_label_position
                .or_else(|| record.packing_decoration.label_position.map(code))
                .unwrap_or_default()
        })
    }

    pub(crate) fn icon_position(&self, node: usize) -> Option<i8> {
        self.node_state[node].source_icon_position.or_else(|| {
            self.ordered_graph.nodes[node]
                .packing_decoration
                .icon_position
                .map(code)
        })
    }

    /// Installs source caption positions, including live icons with Unset
    /// positions and the source-only border and unlocked positions.
    pub(crate) fn set_decoration_positions(
        &mut self,
        node: usize,
        label: Option<i8>,
        icon: Option<i8>,
    ) {
        let decoration = &mut self.ordered_graph.nodes[node].packing_decoration;
        decoration.label_position = label.and_then(position);
        decoration.icon_position = icon.and_then(position);
        let state = &mut self.node_state[node];
        state.source_label_position =
            label.filter(|&code| code != 0 && decoration.label_position.is_none());
        state.source_icon_position = icon.filter(|_| decoration.icon_position.is_none());
    }
}

fn code(position: Position) -> i8 {
    let ordinal = |align| match align {
        Alignment::Near => 0,
        Alignment::Middle => 1,
        Alignment::Far => 2,
    };
    match position {
        Position::Top(x) => 1 + ordinal(x),
        Position::Left(y) => 4 + ordinal(y),
        Position::Right(y) => 7 + ordinal(y),
        Position::Bottom(x) => 10 + ordinal(x),
        Position::Inside(x, y) => 13 + ordinal(x) + 3 * ordinal(y),
    }
}

fn position(code: i8) -> Option<Position> {
    let alignments = [Alignment::Near, Alignment::Middle, Alignment::Far];
    let code = usize::try_from(code.checked_sub(1)?).ok()?;
    let aligned = alignments[code % 3];
    Some(match code / 3 {
        0 => Position::Top(aligned),
        1 => Position::Left(aligned),
        2 => Position::Right(aligned),
        3 => Position::Bottom(aligned),
        row @ 4..=6 => Position::Inside(aligned, alignments[row - 4]),
        _ => return None,
    })
}
