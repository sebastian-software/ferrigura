// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/internal/engine/compound_routes.go.

use super::{CloneError, GraphArena};
use crate::geometry::Box;
use crate::limits::{
    Cancellation, MAX_ENGINE_WORK_UNITS, MAX_TOPOLOGY_DEPTH, WorkError, WorkGuard,
};
use crate::{Error, Point};

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{CompoundRoutesScenario, source_compound_routes_checkpoints};

impl GraphArena {
    /// Keeps routes that are fully enclosed by the same rigid compound block.
    /// Only the private clone is changed, including on a failed inspection or label pass.
    pub(crate) fn preserve_source_compound_routes(
        &self,
        selected: &Self,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let mut candidate = selected
            .clone_source_view(selected.root(), Some(cancellation))
            .map_err(CloneError::into_layout_error)?;
        let edges = selected.view(selected.root()).edges.iter().copied();
        for (index, edge) in edges.enumerate() {
            let target = candidate.view(candidate.root()).edges[index];
            candidate.ordered_graph.edges[target].is_curve =
                selected.ordered_graph.edges[edge].is_curve;
        }
        let mut work = WorkGuard::new(cancellation, "CompoundRoutes", MAX_ENGINE_WORK_UNITS)
            .map_err(WorkError::into_layout_error)?;
        self.preserve_source_compound_interiors(&mut candidate, cancellation, &mut work)?;
        Ok(candidate)
    }

    fn preserve_source_compound_interiors(
        &self,
        after: &mut Self,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let before = self.view(self.root());
        let root = after.root();
        if before.nodes.len() != after.view(root).nodes.len()
            || before.edges.len() != after.view(root).edges.len()
        {
            return Err(Error::InvalidGraph);
        }
        for (index, &original) in before.nodes.iter().enumerate() {
            let slot = after.view(root).nodes[index];
            let original_body = &self.ordered_graph.nodes[original];
            let decoration = &original_body.packing_decoration;
            let (mut label, mut icon) = (after.label_position(slot), after.icon_position(slot));
            if decoration.label_position_fixed && original_body.label.is_some() {
                let body = &mut after.ordered_graph.nodes[slot];
                body.label.clone_from(&original_body.label);
                body.packing_decoration.label_position_fixed = true;
                label = self.label_position(original);
            }
            if decoration.icon_position_fixed && self.icon_position(original).is_some() {
                after.ordered_graph.nodes[slot]
                    .packing_decoration
                    .icon_position_fixed = true;
                icon = self.icon_position(original);
            }
            after.set_decoration_positions(slot, label, icon);
        }
        for (index, &original) in before.edges.iter().enumerate() {
            work.check().map_err(WorkError::into_layout_error)?;
            let slot = after.view(root).edges[index];
            let original_edge = &self.ordered_graph.edges[original];
            if original_edge.label.is_some()
                && self
                    .edge_labels
                    .get(&original)
                    .is_some_and(|label| label.fixed)
            {
                after.ordered_graph.edges[slot]
                    .label
                    .clone_from(&original_edge.label);
                after.edge_labels.insert(slot, self.edge_labels[&original]);
            }
            let Some(old_root) = self.enclosed_compound_root(original, work)? else {
                continue;
            };
            let new_root = compound_root(after, after.ordered_graph.edges[slot].from)?;
            let old = self.node_state[old_root]
                .top_left
                .ok_or(Error::InvalidGraph)?;
            let new = after.node_state[new_root]
                .top_left
                .ok_or(Error::InvalidGraph)?;
            let (dx, dy) = (new.x - old.x, new.y - old.y);
            let route = &self.edge_routes[&original];
            let mut translated = Vec::with_capacity(route.len());
            for point in route {
                work.step().map_err(WorkError::into_layout_error)?;
                translated.push(Point {
                    x: point.x + dx,
                    y: point.y + dy,
                });
            }
            after.edge_routes.insert(slot, translated);
            after.ordered_graph.edges[slot].is_curve = original_edge.is_curve;
            let original_label = self.edge_labels.get(&original).copied().unwrap_or_default();
            if original_edge.label.is_some() {
                after.ordered_graph.edges[slot]
                    .label
                    .clone_from(&original_edge.label);
                after.edge_labels.insert(slot, original_label);
            } else if let Some(state) = after.edge_labels.get_mut(&slot) {
                state.percentage = original_label.percentage;
            }
        }
        after.view_mut(root).reset_placement_costs();
        after.source_place_labels(root, cancellation)?;
        after.source_normalize(root)?;
        work.finish().map_err(WorkError::into_layout_error)
    }

    fn enclosed_compound_root(
        &self,
        slot: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<usize>, Error> {
        let edge = &self.ordered_graph.edges[slot];
        let root = compound_root(self, edge.from)?;
        let points = self
            .edge_routes
            .get(&slot)
            .map_or(&[][..], |points| points.as_slice());
        if !self.node_state[root].is_container
            || root != compound_root(self, edge.to)?
            || points.len() < 2
        {
            return Ok(None);
        }
        let body = self.node_box(root)?.ok_or(Error::InvalidGraph)?;
        for &point in points {
            work.step().map_err(WorkError::into_layout_error)?;
            if !inside(body, point, [0.0; 2]) {
                return Ok(None);
            }
        }
        let from = self.node_box(edge.from)?.ok_or(Error::InvalidGraph)?;
        let to = self.node_box(edge.to)?.ok_or(Error::InvalidGraph)?;
        if !attached(from, points[0]) || !attached(to, points[points.len() - 1]) {
            return Ok(None);
        }
        let charge_label = |work: &mut WorkGuard<'_>| {
            let length = i64::try_from(points.len()).map_err(|_| Error::WorkLimit)?;
            work.add(length).map_err(WorkError::into_layout_error)
        };
        if let Some(label) = &edge.label {
            if !self
                .edge_labels
                .get(&slot)
                .is_some_and(|state| state.anchor.is_some())
            {
                return Ok(None);
            }
            charge_label(work)?;
            let center = self.source_route_label_top_left(slot).ok().flatten();
            if !center.is_some_and(|top_left| inside(body, top_left, [label.width, label.height])) {
                return Ok(None);
            }
        }
        if let Some(labels) = self.edge_endpoint_labels.get(&slot) {
            for (endpoint, size) in labels.size.iter().enumerate() {
                if size.is_none() {
                    continue;
                }
                charge_label(work)?;
                let caption = self
                    .source_terminal_caption_box(slot, endpoint)
                    .ok()
                    .flatten();
                if !caption.is_some_and(|caption| {
                    inside(
                        body,
                        Point {
                            x: caption.x,
                            y: caption.y,
                        },
                        [caption.width, caption.height],
                    )
                }) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(root))
    }
}

fn compound_root(arena: &GraphArena, mut node: usize) -> Result<usize, Error> {
    for _ in 0..=MAX_TOPOLOGY_DEPTH {
        let Some(parent) = arena.ordered_graph.nodes[node].parent else {
            return Ok(node);
        };
        node = parent;
    }
    Err(Error::InvalidGraph)
}

fn inside(body: Box, point: Point, [width, height]: [f64; 2]) -> bool {
    point.x >= body.x
        && point.y >= body.y
        && point.x + width <= body.x + body.width
        && point.y + height <= body.y + body.height
}

fn attached(body: Box, point: Point) -> bool {
    inside(body, point, [0.0; 2])
        && (point.x == body.x
            || point.x == body.x + body.width
            || point.y == body.y
            || point.y == body.y + body.height)
}
