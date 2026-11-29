// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/model.go (Initialize) and
// internal/layoutgraph/{layout,node}.go (ComputeNodeSpacing, UpdateSpacing).

use crate::layout_graph::source_views::{GraphArena, ViewId};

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
    let container = arena.owning_container(slot);
    let only_child = state.graph.is_some_and(|view| {
        arena
            .containers(view)
            .get(&container)
            .is_some_and(|siblings| siblings.len() == 1)
    });
    NodeContext {
        shape: arena.source_shape_kind(slot),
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
        label_position: arena.label_position(slot),
        icon_position: arena.icon_position(slot),
        label_fixed: decoration.label_position_fixed,
        icon_fixed: decoration.icon_position_fixed,
        margin: state.margin,
        padding: state.padding,
    }
}

fn write(arena: &mut GraphArena, slot: usize, decorations: Decorations) {
    arena.set_decoration_positions(slot, decorations.label_position, decorations.icon_position);
    let node = &mut arena.ordered_graph.nodes[slot];
    let state = &mut arena.node_state[slot];
    node.packing_decoration.label_position_fixed = decorations.label_fixed;
    node.packing_decoration.icon_position_fixed = decorations.icon_fixed;
    state.margin = decorations.margin;
    state.padding = decorations.padding;
}
