// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/label/label.go.

use super::GraphArena;
use crate::label_geometry::{CaptionAlignment as Alignment, CaptionPosition as Position};
use crate::layout_graph::Shape;
use crate::node_shape::D2ShapeKind;

pub(crate) const MAX_ICON_SIZE: f64 = 64.0;
pub(crate) const INSIDE_MIDDLE_CENTER: i8 = 17;

impl GraphArena {
    /// Replaces the shape bound to a node's existing box when Go recognizes the type.
    pub(in crate::layout_graph) fn set_source_shape_type(&mut self, node: usize, name: &str) {
        let Some(kind) = D2ShapeKind::from_type_name(name) else {
            return;
        };
        self.ordered_graph.nodes[node].shape = kind.into();
        let state = &mut self.node_state[node];
        state.source_shape = Some(kind);
        state.source_shape_is_unset = name.is_empty();
        state.is_sequence_step = kind == D2ShapeKind::Step;
        state.table_columns = 0;
        self.graph_json_metadata.set_raw_columns(node, None);
    }

    /// Row-specific ports are owned by the current table shape.
    pub(in crate::layout_graph) fn set_source_num_columns(&mut self, node: usize, columns: i64) {
        if self.source_shape_kind(node) == D2ShapeKind::Table {
            let count = usize::try_from(columns).ok();
            self.node_state[node].table_columns = count.unwrap_or_default();
            self.graph_json_metadata
                .set_raw_columns(node, count.is_none().then_some(columns));
        }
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

pub(super) fn outside_position(position: i8) -> bool {
    (1..=12).contains(&position)
}
