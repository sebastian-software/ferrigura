// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/model.go (Initialize) and
// internal/layoutgraph/{layout,node}.go (ComputeNodeSpacing, UpdateSpacing).

use crate::labeling::{CaptionAlignment as Alignment, CaptionPosition as Position};
use crate::layout_graph::{
    Shape,
    source_views::{GraphArena, ViewId},
};
use crate::ovg_seed::D2ShapeKind;

use super::{Decorations, NodeContext};

pub(in crate::source_engine) fn apply_to_view(arena: &mut GraphArena, view: ViewId) {
    let count = arena.view(view).nodes.len();
    for index in 0..count {
        let slot = arena.view(view).nodes[index];
        initialize_node(arena, slot);
        if let Some(&sequence) = arena.sequences(view).get(&slot) {
            for member_index in 0..arena.sequence_records[sequence.0].nodes.len() {
                let member = arena.sequence_records[sequence.0].nodes[member_index];
                initialize_node(arena, member);
            }
        }
    }
    for index in 0..count {
        let slot = arena.view(view).nodes[index];
        update_spacing(arena, slot);
    }
}

fn initialize_node(arena: &mut GraphArena, slot: usize) {
    let context = node_context(arena, slot);
    let mut decorations = read(arena, slot);
    decorations.initialize(&context);
    write(arena, slot, decorations);
}

fn update_spacing(arena: &mut GraphArena, slot: usize) {
    let context = node_context(arena, slot);
    let mut decorations = read(arena, slot);
    decorations.update_spacing(&context);
    write(arena, slot, decorations);
}

fn node_context(arena: &GraphArena, slot: usize) -> NodeContext {
    let node = &arena.ordered_graph.nodes[slot];
    let state = &arena.node_state[slot];
    let owned_vessel = |vessel: &usize| arena.node_state[*vessel].graph.is_some();
    let container = state
        .cluster
        .and_then(|id| arena.cluster_records[id.0].vessel)
        .filter(owned_vessel)
        .or_else(|| {
            state
                .sequence
                .and_then(|id| arena.sequence_records[id.0].vessel)
                .filter(owned_vessel)
        })
        .map_or(node.parent, |vessel| {
            arena.ordered_graph.nodes[vessel].parent
        });
    let only_child = state.graph.is_some_and(|view| {
        arena
            .containers(view)
            .get(&container)
            .is_some_and(|siblings| siblings.len() == 1)
    });
    NodeContext {
        shape: match node.shape {
            Shape::Square => D2ShapeKind::Square,
            Shape::Diamond => D2ShapeKind::Diamond,
            Shape::Circle => D2ShapeKind::Circle,
            Shape::Oval => D2ShapeKind::Oval,
            Shape::Cylinder => D2ShapeKind::Cylinder,
            Shape::Hexagon => D2ShapeKind::Hexagon,
            Shape::Table => D2ShapeKind::Table,
        },
        is_container: state.is_container,
        only_child,
        is_3d: node.packing_decoration.is_3d,
        is_multiple: node.packing_decoration.is_multiple,
        dimensions: [node.width, node.height],
        label_size: node.label.as_ref().map(|label| [label.width, label.height]),
    }
}

fn read(arena: &GraphArena, slot: usize) -> Decorations {
    let node = &arena.ordered_graph.nodes[slot];
    let state = &arena.node_state[slot];
    let decoration = node.packing_decoration;
    Decorations {
        label_position: node
            .label
            .as_ref()
            .map(|_| decoration.label_position.map_or(0, code)),
        icon_position: decoration.icon_position.map(code),
        label_fixed: decoration.label_position_fixed,
        icon_fixed: decoration.icon_position_fixed,
        margin: state.margin,
        padding: state.padding,
    }
}

fn write(arena: &mut GraphArena, slot: usize, decorations: Decorations) {
    let node = &mut arena.ordered_graph.nodes[slot];
    let state = &mut arena.node_state[slot];
    node.packing_decoration.label_position = decorations.label_position.and_then(position);
    node.packing_decoration.icon_position = decorations.icon_position.and_then(position);
    node.packing_decoration.label_position_fixed = decorations.label_fixed;
    node.packing_decoration.icon_position_fixed = decorations.icon_fixed;
    state.margin = decorations.margin;
    state.padding = decorations.padding;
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
