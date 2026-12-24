// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go.

use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::geometry::source_mul_add;

use super::{
    Error, GraphArena, SourceOvgBuild, SourceRouteGuard, SourceTreeRoute, TreeVisibility, ViewId,
};
use crate::Point;
use crate::geometry::Box;
use crate::layout_graph::geometry::{go_max, go_min};

use super::super::{
    route_caption_cost::SourceRouteCaption,
    selected_routes::{SelectedRouteWork, SourceRoute, segment_endpoints},
};

#[derive(Default)]
pub(in super::super) struct TreeCaptionPlan {
    pub(in super::super) reopened: FastHashSet<usize>,
    parents: FastHashMap<usize, usize>,
    counts: FastHashMap<usize, usize>,
}

impl GraphArena {
    /// Identifies the prepared tree branches to reopen for alternate caption
    /// ports. The caller retains all original ready routes as fallback.
    pub(in super::super) fn source_tree_annotation_candidates(
        &self,
        view: ViewId,
        visibility: &impl TreeVisibility,
        tree_routes: &[SourceTreeRoute],
        ready_route_count: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<TreeCaptionPlan, Error> {
        let mut plan = TreeCaptionPlan::default();
        for route in tree_routes {
            if let Some(parent) = route.parent_annotation {
                plan.parents.insert(route.edge, parent);
                *plan.counts.entry(parent).or_default() += 1;
            }
        }
        let mut competing = false;
        for (&parent, count) in &mut plan.counts {
            work.step(stage)?;
            if *count > visibility.ports(parent).len() {
                *count = 0;
            } else if *count > 1 {
                competing = true;
            }
        }
        if !competing || ready_route_count != self.view(view).edges.len() {
            return Ok(plan);
        }
        // The source pass checks every prepared route, including any loop with
        // no annotated parent. Loops are interleaved by the route coordinator.
        for _ in 0..ready_route_count {
            work.step(stage)?;
        }
        for (&edge, &parent) in &plan.parents {
            if plan.counts[&parent] > 1 {
                plan.reopened.insert(edge);
            }
        }
        Ok(plan)
    }

    pub(super) fn tree_caption_present(&self, edge: usize, end: usize) -> bool {
        self.edge_endpoint_labels
            .get(&edge)
            .is_some_and(|metadata| metadata.size[end].is_some())
            || self
                .edge_route_metadata
                .get(&edge)
                .is_some_and(|metadata| metadata.endpoint_text[end].is_some())
    }
}

impl TreeCaptionPlan {
    pub(in super::super) fn has_opposing_pair(&self) -> bool {
        self.parents.len() == 2
    }

    pub(in super::super) fn clear_nodes(
        &self,
        arena: &GraphArena,
        routes: &[SourceRoute],
        nodes: [&[usize]; 2],
        work: &mut impl SelectedRouteWork,
    ) -> Result<bool, Error> {
        work.bind()?;
        for route in routes {
            work.step()?;
            if !self
                .parents
                .get(&route.edge)
                .is_some_and(|parent| self.counts[parent] > 1)
            {
                continue;
            }
            work.add(route.points.len())?;
            let points = segment_endpoints(&route.points);
            let source = arena.source_position_route_caption(route.edge, 0, &points)?;
            let target = arena.source_position_route_caption(route.edge, 1, &points)?;
            for &node in nodes.into_iter().flatten() {
                work.step()?;
                if arena.node_state[node].is_container {
                    continue;
                }
                let body = arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
                if [&source, &target]
                    .into_iter()
                    .flatten()
                    .any(|caption| overlaps(caption.area, body))
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub(in super::super) fn obscures_opposing(
        &self,
        arena: &GraphArena,
        ready: &[SourceRoute],
        selected: &[SourceRoute],
        nodes: [&[usize]; 2],
        work: &mut impl SelectedRouteWork,
    ) -> Result<bool, Error> {
        if !self.has_opposing_pair() {
            return Ok(false);
        }
        let mut reversed = 0;
        for (&slot, &parent) in &self.parents {
            let edge = &arena.ordered_graph.edges[slot];
            if arena.ordered_graph.nodes[parent].incident_edges.len() < 3
                || edge.label.is_some()
                || edge.from == parent && arena.tree_caption_present(slot, 1)
                || edge.to == parent && arena.tree_caption_present(slot, 0)
            {
                return Ok(false);
            }
            reversed += usize::from(edge.reversed_for_layout);
        }
        if reversed != 1 {
            return Ok(false);
        }
        for (separating, routes) in [(true, selected), (false, ready)] {
            let mut first: Option<(SourceRouteCaption, Point)> = None;
            for route in routes {
                work.step()?;
                let Some(&parent) = self.parents.get(&route.edge) else {
                    continue;
                };
                work.add(route.points.len())?;
                let points = segment_endpoints(&route.points);
                if separating && points.len() != 3 {
                    return Ok(false);
                }
                let end = usize::from(arena.ordered_graph.edges[route.edge].to == parent);
                let Some(caption) =
                    arena.source_position_route_caption(route.edge, end, &points)?
                else {
                    return Ok(false);
                };
                if caption.area.width <= 0.0 || caption.area.height <= 0.0 {
                    return Ok(false);
                }
                let port = if end == 0 {
                    points[0]
                } else {
                    points[points.len() - 1]
                };
                let Some((first, first_port)) = first.as_ref() else {
                    first = Some((caption, port));
                    continue;
                };
                let overlap = overlaps(first.area, caption.area);
                if separating {
                    let body = arena.node_box(parent)?.ok_or(Error::InvalidGraph)?;
                    let center = Point {
                        x: source_mul_add(body.width, 0.5, body.x),
                        y: source_mul_add(body.height, 0.5, body.y),
                    };
                    let same_face = port.x == first_port.x
                        && straddle(port.y, first_port.y, center.y)
                        || port.y == first_port.y && straddle(port.x, first_port.x, center.x);
                    if !same_face || !overlap {
                        return Ok(false);
                    }
                    break;
                }
                if overlap || port != *first_port {
                    return Ok(false);
                }
                return self.clear_nodes(arena, ready, nodes, work);
            }
        }
        Ok(false)
    }
}

fn overlaps(a: Box, b: Box) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

fn straddle(first: f64, other: f64, center: f64) -> bool {
    go_min(first, other) < center - 1.0 && go_max(first, other) > center + 1.0
}

#[cfg(test)]
mod tests;
