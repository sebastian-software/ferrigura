// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/routed_container.go.

use std::collections::HashSet;

use super::{Error, GraphArena, ViewId, WorkError, WorkGuard, finish, step};
use crate::geometry::Box;
use crate::node_shape::D2ShapeKind;
use crate::placement::routed_container::{preserves_endpoint, preserves_route, valid_box};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoutedBox {
    SideConstraints,
    Original,
    Proposed,
}

impl GraphArena {
    pub(super) fn packing_routed_container_decision(
        &self,
        view: ViewId,
        root: usize,
        original: Box,
        incident: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<RoutedBox, Error> {
        step(work)?;
        if self.node_state[root].graph != Some(view) {
            return Ok(RoutedBox::Original);
        }
        if incident.is_empty() {
            finish(work)?;
            return Ok(RoutedBox::SideConstraints);
        }
        let Some(proposed) = self.node_box(root)? else {
            return Ok(RoutedBox::Original);
        };

        let descendants = self
            .all_descendants_with_work(view, Some(root), true, work)
            .map_err(WorkError::into_layout_error)?;
        let mut members = HashSet::with_capacity(descendants.len());
        for node in descendants {
            step(work)?;
            members.insert(node);
        }
        let mut affected = Vec::with_capacity(incident.len());
        let mut affected_set = HashSet::with_capacity(incident.len());
        for &slot in &self.view(view).edges {
            step(work)?;
            let Some(edge) = self.ordered_graph.edges.get(slot) else {
                return Ok(RoutedBox::Original);
            };
            if [edge.from, edge.to]
                .into_iter()
                .any(|node| node == root || members.contains(&node))
            {
                if !affected_set.insert(slot) {
                    return Ok(RoutedBox::Original);
                }
                affected.push(slot);
            }
        }
        let mut incident_set = HashSet::with_capacity(incident.len());
        for &slot in incident {
            step(work)?;
            let Some(edge) = self.ordered_graph.edges.get(slot) else {
                return Ok(RoutedBox::Original);
            };
            if ![edge.from, edge.to].contains(&root)
                || !incident_set.insert(slot)
                || !affected_set.contains(&slot)
            {
                return Ok(RoutedBox::Original);
            }
        }

        let shape = self.source_shape_kind(root);
        let body = &self.ordered_graph.nodes[root];
        if !self.node_state[root].is_container
            || !shape.is_rectangular()
            || matches!(
                shape,
                D2ShapeKind::Image
                    | D2ShapeKind::Code
                    | D2ShapeKind::Table
                    | D2ShapeKind::Class
                    | D2ShapeKind::Text
            )
            || body.packing_decoration.is_3d
            || body.packing_decoration.is_multiple
            || !valid_box(original)
            || !valid_box(proposed)
            || proposed.x < original.x
            || proposed.y < original.y
            || proposed.right() > original.right()
            || proposed.bottom() > original.bottom()
            || body.fixed_top_left.is_some() && [proposed.x, proposed.y] != [original.x, original.y]
        {
            return Ok(RoutedBox::Original);
        }

        let mut checked = HashSet::with_capacity(incident.len());
        for &slot in &body.incident_edges {
            step(work)?;
            let Some(edge) = self.ordered_graph.edges.get(slot) else {
                return Ok(RoutedBox::Original);
            };
            let route = self
                .edge_routes
                .get(&slot)
                .map_or(&[][..], |points| points.as_slice());
            if edge.from == edge.to
                || route.len() < 2
                || !incident_set.contains(&slot)
                || !checked.insert(slot)
            {
                return Ok(RoutedBox::Original);
            }
            let (adjacent, endpoint) = if edge.from == root {
                (edge.to, route[0])
            } else if edge.to == root {
                (edge.from, route[route.len() - 1])
            } else {
                return Ok(RoutedBox::Original);
            };
            step(work)?;
            if !preserves_endpoint(original, proposed, endpoint) {
                return Ok(RoutedBox::Original);
            }
            if self.source_packing_descends_from(adjacent, Some(root), work)? {
                return Ok(RoutedBox::Original);
            }
        }
        if checked.is_empty() || checked.len() != incident_set.len() {
            return Ok(RoutedBox::Original);
        }

        let preserved =
            self.packing_affected_routes_preserved(&affected, original, proposed, work)?;
        finish(work)?;
        Ok(if preserved {
            RoutedBox::Proposed
        } else {
            RoutedBox::Original
        })
    }

    fn packing_affected_routes_preserved(
        &self,
        affected: &[usize],
        original: Box,
        proposed: Box,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for &slot in affected {
            step(work)?;
            let edge = &self.ordered_graph.edges[slot];
            let route = self
                .edge_routes
                .get(&slot)
                .map_or(&[][..], |points| points.as_slice());
            if !preserves_route(
                original,
                proposed,
                route,
                edge.is_curve,
                edge.border_radius.as_deref(),
                work,
            )? {
                return Ok(false);
            }
        }
        finish(work)?;
        Ok(true)
    }
}
