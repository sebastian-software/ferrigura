// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{
    OrientationContext, OrientationTrial, direct_axes, direct_component, mirror::mirror_axes,
};
use crate::Error;
use crate::layout_graph::Direction;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::{SequenceEdgeFacts, TreeId, TreeView};
use crate::limits::{CancelReason, Cancellation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerDirectScenario {
    graph: TreePreprocessInput,
    container: Option<usize>,
    direction: Option<Direction>,
    trial: Option<OrientationTrial>,
    #[serde(default)]
    invisible: Vec<usize>,
    #[serde(default)]
    detached: Vec<usize>,
    active_edges: Option<Vec<usize>>,
    cancel_at: usize,
    #[serde(default)]
    apply_geometry: bool,
    mirror_axes: Option<[bool; 2]>,
    #[serde(default)]
    loop_offsets: Vec<(usize, [f64; 4])>,
    #[serde(default)]
    tree_directions: Vec<(usize, Direction)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    mirror: [bool; 2],
    trial: Option<OrientationTrial>,
    disabled: bool,
    polls: usize,
    failure: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origins: Option<Vec<Option<crate::Point>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tree_directions: Option<Vec<Option<Direction>>>,
}

/// Observes the exact Go-matched direction/vote selection before mutation.
///
/// # Errors
/// Returns an error if the fixture graph or a slot is malformed.
pub fn container_direct_checkpoint(
    input: ContainerDirectScenario,
) -> Result<impl Serialize, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    if let Some(direction) = input.direction {
        arena
            .directions_mut(view)
            .insert(input.container, direction);
    }
    for node in input.detached {
        arena
            .node_state
            .get_mut(node)
            .ok_or(Error::InvalidGraph)?
            .graph = None;
    }
    for edge in input.invisible {
        if edge >= arena.ordered_graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        arena.sequence_edge_facts.insert(
            edge,
            SequenceEdgeFacts {
                invisible: true,
                ..SequenceEdgeFacts::default()
            },
        );
    }
    if let Some(edges) = input.active_edges {
        if edges
            .iter()
            .any(|&edge| edge >= arena.ordered_graph.edges.len())
        {
            return Err(Error::InvalidGraph);
        }
        arena.view_mut(view).edges = edges;
    }

    for (node, offsets) in input.loop_offsets {
        arena
            .node_state
            .get_mut(node)
            .ok_or(Error::InvalidGraph)?
            .loop_offsets = Some(offsets);
    }
    if !input.tree_directions.is_empty() {
        let mut index = std::collections::HashMap::new();
        for (node, direction) in input.tree_directions {
            if node >= arena.node_state.len() {
                return Err(Error::InvalidGraph);
            }
            index.insert(node, TreeId(arena.tree_records.len()));
            arena.tree_records.push(TreeView {
                node,
                parent: None,
                children: Vec::new(),
                sentinel_edge: None,
                orientation: Some(direction),
            });
        }
        arena.replace_node_to_tree(view, index);
    }
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let mut output = Capture {
        mirror: [false; 2],
        trial: input.trial,
        disabled: false,
        polls: 0,
        failure: None,
        origins: None,
        tree_directions: None,
    };
    let position_children = |arena: &mut crate::layout_graph::source_views::GraphArena,
                             node: usize| {
        // This unscoped observation covers leaf movements. See the source
        // engine's Local callback for geometry of live container children.
        if arena.node_state[node].is_container {
            return Err(Error::UnsupportedGraph);
        }
        Ok(())
    };
    let result = (|| {
        if let Some(axes) = input.mirror_axes {
            mirror_axes(&mut arena, view, axes, cancellation, position_children)?;
        } else {
            output.disabled = OrientationContext::preflight(&arena, view, cancellation)?.disabled;
            if input.apply_geometry {
                direct_component(
                    &mut arena,
                    view,
                    input.container,
                    output.trial.as_mut(),
                    cancellation,
                    position_children,
                )?;
            } else {
                output.mirror = direct_axes(
                    &arena,
                    view,
                    input.container,
                    output.trial.as_mut(),
                    cancellation,
                )?;
            }
        }
        Ok(())
    })();
    if input.apply_geometry || input.mirror_axes.is_some() {
        output.origins = Some(arena.node_state.iter().map(|node| node.top_left).collect());
    }
    match result {
        Ok(()) => {}
        Err(Error::Cancelled) => output.failure = Some("cancelled"),
        Err(error) => return Err(error),
    }
    if !arena.tree_records.is_empty() {
        output.tree_directions = Some(
            arena
                .tree_records
                .iter()
                .map(|tree| tree.orientation)
                .collect(),
        );
    }
    output.polls = polls.get();
    Ok(output)
}

#[cfg(test)]
mod tests;
