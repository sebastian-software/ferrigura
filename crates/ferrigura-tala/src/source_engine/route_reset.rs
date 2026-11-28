// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go (resetFullLayoutRouteState).

use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::route_output::Anchor;

pub(super) fn reset(arena: &mut GraphArena, view: ViewId) {
    for index in 0..arena.view(view).edges.len() {
        let slot = arena.view(view).edges[index];
        let edge = &mut arena.ordered_graph.edges[slot];
        arena.edge_routes.remove(&slot);
        if let Some(label) = arena.edge_labels.get_mut(&slot)
            && (edge.label.is_none() || !label.fixed)
        {
            label.percentage = 0.0;
            if edge.label.is_some()
                && matches!(
                    label.anchor,
                    Some(Anchor::UnlockedTop | Anchor::UnlockedMiddle | Anchor::UnlockedBottom)
                )
            {
                label.anchor = None;
            }
        }
        edge.is_curve = false;
    }
    let view = arena.view_mut(view);
    view.routing_costs = Default::default();
    view.edge_length_cache.clear();
}

#[cfg(test)]
mod tests;
