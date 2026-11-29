// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/quality/{inspection,inspection_geometry,inspection_labels,crossings}.go.

use super::{GraphArena, ViewId, decorations::outside_position};
use crate::Error;
use crate::layout_graph::geometry::{
    box_covers as covers, boxes_overlap as overlaps, source_hypot,
};
use crate::limits::{Cancellation, MAX_TOPOLOGY_DEPTH, WorkError, WorkGuard};
use crate::node_shape::D2ShapeKind;
use crate::{
    geometry::Box,
    quality::{
        inspection::{Inspection, enters},
        routes::classify_crossing,
    },
};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

const STAGE: &str = "Inspect";

impl GraphArena {
    pub(crate) fn source_inspect(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        limit: i64,
        observe: impl FnOnce(i64),
    ) -> Result<Inspection, Error> {
        self.validate_source_positioned_selection(view, &[], STAGE, cancellation)?;
        let mut guard =
            WorkGuard::new(cancellation, STAGE, limit).map_err(WorkError::into_layout_error)?;
        let inspector = Inspector { arena: self, view };
        let result = inspector.measure(&mut guard);
        observe(guard.used());
        result
    }
}

struct Inspector<'a> {
    arena: &'a GraphArena,
    view: ViewId,
}

impl Inspector<'_> {
    fn measure(&self, guard: &mut WorkGuard<'_>) -> Result<Inspection, Error> {
        let mut result = Inspection::default();
        let visible = self.measure_routes(&mut result, guard)?;
        self.count_crossings(&visible, &mut result, guard)?;
        self.measure_geometry(&mut result, guard)?;
        self.measure_labels(&mut result, guard)?;
        if !result.route_length.is_finite() || !result.detour.is_finite() {
            return Err(Error::InvalidGraph);
        }
        guard.finish().map_err(WorkError::into_layout_error)?;
        Ok(result)
    }

    fn measure_routes(
        &self,
        result: &mut Inspection,
        guard: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let graph = self.arena.view(self.view);
        let mut scale = 0.0;
        let mut count = 0_usize;
        for &slot in &graph.nodes {
            step(guard)?;
            let state = &self.arena.node_state[slot];
            if !state.is_container && !state.invisible {
                let node = &self.arena.ordered_graph.nodes[slot];
                scale += (node.width + node.height) / 2.0;
                count += 1;
            }
        }
        let scale = (scale / count.max(1) as f64).max(1.0);
        let mut visible = Vec::with_capacity(graph.edges.len());
        for &slot in &graph.edges {
            step(guard)?;
            if self.edge_invisible(slot) {
                continue;
            }
            visible.push(slot);
            let route = self.route(slot);
            let mut length = 0.0;
            for pair in route.windows(2) {
                step(guard)?;
                length += source_hypot(pair[1].x - pair[0].x, pair[1].y - pair[0].y);
            }
            result.route_length += length / scale;
            let edge = &self.arena.ordered_graph.edges[slot];
            if edge.from != edge.to
                && let [first, .., last] = route
            {
                let direct = (last.x - first.x).abs() + (last.y - first.y).abs();
                result.detour += (length - direct).max(0.0) / scale.max(direct);
            }
        }
        Ok(visible)
    }

    fn count_crossings(
        &self,
        visible: &[usize],
        result: &mut Inspection,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut crossings = 0_i64;
        for (index, &slot) in visible.iter().enumerate() {
            step(guard)?;
            for &other in &visible[index + 1..] {
                step(guard)?;
                let curved = self.is_curve(slot) || self.is_curve(other);
                for leg in self.route(slot).windows(2) {
                    step(guard)?;
                    for other_leg in self.route(other).windows(2) {
                        step(guard)?;
                        let (crosses, interior) =
                            classify_crossing(leg[0], leg[1], other_leg[0], other_leg[1]);
                        crossings += i64::from(crosses);
                        result.interior_crossings += i64::from(interior && !curved);
                    }
                }
            }
        }
        result.crossings = crossings;
        Ok(())
    }

    fn measure_geometry(
        &self,
        result: &mut Inspection,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let graph = self.arena.view(self.view);
        for (index, &slot) in graph.nodes.iter().enumerate() {
            step(guard)?;
            if !self.visible_rectangle(slot) {
                continue;
            }
            let body = self.body(slot)?;
            for &other in &graph.nodes[index + 1..] {
                step(guard)?;
                if self.visible_rectangle(other)
                    && overlaps(body, self.body(other)?, 0.0)
                    && !self.descendant(slot, other, guard)?
                    && !self.descendant(other, slot, guard)?
                {
                    result.node_overlaps += 1;
                }
            }
            for &edge in &graph.edges {
                step(guard)?;
                if self.edge_invisible(edge) || self.is_curve(edge) {
                    continue;
                }
                let route = self.route(edge);
                let record = &self.arena.ordered_graph.edges[edge];
                if self.endpoint_ancestor(edge, slot, guard)?
                    && record.from != slot
                    && record.to != slot
                {
                    continue;
                }
                for (index, pair) in route.windows(2).enumerate() {
                    step(guard)?;
                    if (index == 0 && record.from == slot)
                        || (index + 2 == route.len() && record.to == slot)
                    {
                        continue;
                    }
                    if enters(body, pair[0], pair[1]) {
                        result.route_obstructions += 1;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn measure_labels(
        &self,
        result: &mut Inspection,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(guard)?;
        let graph = self.arena.view(self.view);
        let mut labels = Vec::new();
        for &slot in &graph.nodes {
            step(guard)?;
            if self.arena.node_state[slot].invisible {
                continue;
            }
            let node = &self.arena.ordered_graph.nodes[slot];
            let host = self.arena.source_label_host(slot)?;
            if let Some(measured) = &node.label
                && let Some(position) = self.arena.label_position(slot).filter(|&value| value != 0)
            {
                if outside_position(position) {
                    charge(guard, 4 * graph.nodes.len())?;
                }
                add_label(
                    &mut labels,
                    Owner::Node(slot),
                    host.caption_box(position, [measured.width, measured.height]),
                );
            }
            if let Some(position) = self.arena.icon_position(slot)
                && self.arena.source_shape_kind(slot) != D2ShapeKind::Image
            {
                if outside_position(position) {
                    charge(guard, 4 * graph.nodes.len())?;
                }
                add_label(&mut labels, Owner::Node(slot), host.icon_box(position));
            }
        }
        let mut visible = Vec::with_capacity(graph.edges.len());
        for &slot in &graph.edges {
            step(guard)?;
            if self.edge_invisible(slot) {
                continue;
            }
            visible.push(slot);
            let size = self.route(slot).len();
            if size < 2 {
                continue;
            }
            let edge = &self.arena.ordered_graph.edges[slot];
            if let Some(measured) = &edge.label
                && self
                    .arena
                    .edge_labels
                    .get(&slot)
                    .is_some_and(|label| label.anchor.is_some())
            {
                charge(guard, size)?;
                let top_left = self
                    .arena
                    .source_route_label_top_left(slot)?
                    .ok_or(Error::InvalidGraph)?;
                add_label(
                    &mut labels,
                    Owner::Edge(slot),
                    Box {
                        x: top_left.x,
                        y: top_left.y,
                        width: measured.width,
                        height: measured.height,
                    },
                );
            }
            if let Some(decorations) = self.arena.edge_endpoint_labels.get(&slot) {
                for (endpoint, size_value) in decorations.size.iter().enumerate() {
                    if size_value.is_some() {
                        charge(guard, size)?;
                        let body = self
                            .arena
                            .source_terminal_caption_box(slot, endpoint)?
                            .ok_or(Error::InvalidGraph)?;
                        add_label(&mut labels, Owner::Edge(slot), body);
                    }
                }
            }
        }
        for (index, &(owner, area)) in labels.iter().enumerate() {
            step(guard)?;
            for &(_, other) in &labels[..index] {
                step(guard)?;
                result.text_occlusions += i64::from(overlaps(area, other, 0.0));
            }
            for &slot in &graph.nodes {
                step(guard)?;
                if !self.visible_rectangle(slot) {
                    continue;
                }
                let body = self.body(slot)?;
                if !overlaps(area, body, 0.0) {
                    continue;
                }
                let ancestor = match owner {
                    Owner::Node(node) => self.descendant(node, slot, guard)?,
                    Owner::Edge(edge) => {
                        let record = &self.arena.ordered_graph.edges[edge];
                        self.endpoint_ancestor(edge, slot, guard)?
                            && record.from != slot
                            && record.to != slot
                    }
                };
                if !ancestor || !covers(body, area) {
                    result.text_occlusions += 1;
                }
            }
            for &edge in &visible {
                step(guard)?;
                if owner == Owner::Edge(edge) || self.is_curve(edge) {
                    continue;
                }
                for pair in self.route(edge).windows(2) {
                    step(guard)?;
                    if enters(area, pair[0], pair[1]) {
                        result.text_occlusions += 1;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn visible_rectangle(&self, slot: usize) -> bool {
        !self.arena.node_state[slot].invisible
            && self.arena.source_shape_kind(slot).is_rectangular()
    }

    fn body(&self, slot: usize) -> Result<Box, Error> {
        self.arena.node_box(slot)?.ok_or(Error::InvalidGraph)
    }

    fn route(&self, slot: usize) -> &[crate::Point] {
        self.arena
            .edge_routes
            .get(&slot)
            .map_or(&[][..], |points| points.as_slice())
    }

    fn edge_invisible(&self, slot: usize) -> bool {
        self.arena
            .sequence_edge_facts
            .get(&slot)
            .is_some_and(|facts| facts.invisible)
    }

    fn is_curve(&self, slot: usize) -> bool {
        self.arena.ordered_graph.edges[slot].is_curve
    }

    fn descendant(
        &self,
        mut node: usize,
        ancestor: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for depth in 0..=MAX_TOPOLOGY_DEPTH {
            step(guard)?;
            if node == ancestor {
                return Ok(true);
            }
            if depth == MAX_TOPOLOGY_DEPTH {
                return Err(Error::InvalidGraph);
            }
            let Some(parent) = self.arena.ancestry_parent(node) else {
                return Ok(false);
            };
            node = parent;
        }
        unreachable!()
    }

    fn endpoint_ancestor(
        &self,
        edge: usize,
        node: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let edge = &self.arena.ordered_graph.edges[edge];
        Ok(self.descendant(edge.from, node, guard)? || self.descendant(edge.to, node, guard)?)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Owner {
    Node(usize),
    Edge(usize),
}

fn add_label(labels: &mut Vec<(Owner, Box)>, owner: Owner, area: Box) {
    if area.width > 0.0 && area.height > 0.0 {
        labels.push((owner, area));
    }
}

fn step(guard: &mut WorkGuard<'_>) -> Result<(), Error> {
    guard.step().map_err(WorkError::into_layout_error)
}

fn charge(guard: &mut WorkGuard<'_>, size: usize) -> Result<(), Error> {
    guard.add(size as i64).map_err(WorkError::into_layout_error)
}
