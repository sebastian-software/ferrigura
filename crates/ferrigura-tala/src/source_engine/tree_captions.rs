// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{layout,packed_tree_tile}.go.

use serde::Deserialize;

use crate::Error;
use crate::layout_graph::source_views::{GraphArena, ViewId, plain_caption_spacing};
use crate::limits::Cancellation;

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceTreeCaptionScenario, source_tree_caption_checkpoint};

#[cfg(test)]
mod tests;

/// D2 facts that remain authored even after the selected graph is repositioned.
pub(super) struct TreeCaptionSource {
    node_count: usize,
    authored: Option<Authored>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Authored {
    theme_decoration: bool,
    nodes: Vec<AuthoredNode>,
    edges: Vec<AuthoredEdge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthoredNode {
    attrs: Attributes,
    grid: bool,
    class: bool,
    table: bool,
    aspect_ratio: bool,
    z_index: bool,
    near: bool,
    fixed_axes: [bool; 2],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthoredEdge {
    attrs: Attributes,
    ends: [Option<Attributes>; 2],
    z_index: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attributes {
    description: String,
    icon: bool,
    link: bool,
    tooltip: bool,
    classes: bool,
    language: bool,
    paint: bool,
    stroke_width: bool,
    stroke_tween: bool,
}

impl Attributes {
    fn plain(&self) -> bool {
        !self.icon
            && !self.link
            && !self.tooltip
            && !self.classes
            && !self.language
            && !self.paint
            && !self.stroke_tween
    }

    fn plain_endpoint(&self) -> bool {
        self.plain() && self.description.len() <= 1024 && plain_caption_spacing(&self.description)
    }
}

impl TreeCaptionSource {
    /// The measured Ferrigura adapter has no D2 theme, overrides, or endpoint annotation fields.
    pub(super) fn measured(original: &GraphArena) -> Self {
        Self {
            node_count: original.view(original.root()).nodes.len(),
            authored: None,
        }
    }

    fn supports_comparison(&self) -> bool {
        self.authored.as_ref().is_none_or(|authored| {
            !authored.theme_decoration
                && authored.nodes.iter().all(|node| {
                    node.attrs.plain()
                        && !node.attrs.stroke_width
                        && !node.grid
                        && !node.class
                        && !node.table
                        && !node.aspect_ratio
                        && !node.z_index
                })
                && authored.edges.iter().all(|edge| {
                    edge.attrs.plain()
                        && !edge.z_index
                        && edge.ends.iter().flatten().all(Attributes::plain_endpoint)
                })
        })
    }

    fn locks_tile(&self) -> bool {
        self.authored.as_ref().is_some_and(|authored| {
            authored
                .nodes
                .iter()
                .any(|node| node.near || node.fixed_axes[0] != node.fixed_axes[1])
        })
    }
}

/// Runs the stock whole-layout endpoint-caption repair after the earlier decoration passes.
pub(super) fn refine_competing_captions(
    arena: &mut GraphArena,
    source: &TreeCaptionSource,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    refine_competing_captions_observed(arena, source, cancellation, |_| {})
}

fn refine_competing_captions_observed(
    arena: &mut GraphArena,
    source: &TreeCaptionSource,
    cancellation: Cancellation<'_>,
    observe_face: impl FnOnce(&GraphArena),
) -> Result<(), Error> {
    let root = arena.root();
    if !competing_captions(arena, root) || !source.supports_comparison() {
        return Ok(());
    }
    arena.refine_source_crowded_tree_face(root, cancellation)?;
    observe_face(arena);
    arena.clear_source_packed_tree_tile(root, source.node_count, source.locks_tile())?;
    Ok(())
}

fn competing_captions(arena: &GraphArena, view: ViewId) -> bool {
    let graph = arena.view(view);
    graph.nodes.len() <= 16
        && (2..=16).contains(&graph.edges.len())
        && graph.nodes.iter().any(|&node| {
            arena.ordered_graph.nodes[node]
                .incident_edges
                .iter()
                .filter(|&&edge| {
                    let e = &arena.ordered_graph.edges[edge];
                    arena.edge_endpoint_labels.get(&edge).is_some_and(|labels| {
                        (e.from == node && labels.size[0].is_some())
                            || (e.to == node && labels.size[1].is_some())
                    })
                })
                .take(2)
                .count()
                > 1
        })
}
