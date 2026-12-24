// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{placement,guard}.go.

use super::{GraphArena, ViewId};
use crate::fast_hash::{FastBuildHasher, FastHashSet};
use crate::geometry::Box;
use crate::layout_graph::PackingDecoration;
use crate::layout_graph::geometry::{
    box_covers as covers, box_overlaps_line, boxes_overlap as overlaps,
};
use crate::limits::Cancellation;
use crate::{Error, Point};
use crate::{
    label_geometry::PADDING,
    labeling::{LabelWork, MAX_WORK},
};

mod clusters;
mod edges;
mod nodes;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

const STAGE: &str = "PlaceLabels";

impl GraphArena {
    /// Places node captions, icons, and the movable edge labels for the positioned source graph.
    pub(crate) fn source_place_labels(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.source_place_labels_observed(view, cancellation, MAX_WORK, |_| {})
    }

    pub(crate) fn source_place_new_edge_labels(
        &mut self,
        view: ViewId,
        requested: &[usize],
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        const STAGE: &str = "PlaceNewEdgeLabels";
        self.validate_source_positioned_selection(view, requested, STAGE, cancellation)?;
        let mut work = LabelWork::for_stage(cancellation, STAGE, MAX_WORK)?;
        let placement = LabelPlacement { arena: self, view };
        let graph = self.view(view);
        let mut selected = FastHashSet::with_capacity_and_hasher(requested.len(), FastBuildHasher);
        for &edge in requested {
            work.add(1)?;
            selected.insert(edge);
        }
        let mut obstacles = Vec::new();
        for &edge in &graph.edges {
            work.add(1)?;
            placement.terminal_obstacles_for(edge, &mut obstacles, &mut work)?;
            let record = &self.ordered_graph.edges[edge];
            if record.label.is_some()
                && record.from != record.to
                && (!selected.contains(&edge)
                    || self.edge_labels.get(&edge).is_some_and(|label| label.fixed))
            {
                obstacles.push(placement.reserve_positioned_edge_caption(edge, &mut work)?);
            }
        }
        for &edge in &graph.edges {
            work.add(1)?;
            let record = &self.ordered_graph.edges[edge];
            if record.from == record.to && record.label.is_some() {
                obstacles.push(placement.reserve_positioned_edge_caption(edge, &mut work)?);
            }
        }
        for &node in &graph.nodes {
            work.add(1)?;
            let host = self.source_label_host(node)?;
            if let Some(position) = self.icon_position(node)
                && self.source_shape_kind(node) != crate::node_shape::D2ShapeKind::Image
            {
                obstacles.push(host.icon_box(position));
            }
            if let Some(label) = &self.ordered_graph.nodes[node].label
                && !self.node_state[node].invisible
            {
                obstacles.push(host.caption_box(
                    self.label_position(node).unwrap_or_default(),
                    [label.width, label.height],
                ));
            }
        }
        let updates = placement.edge_label_plan_for(obstacles, Some(requested), &mut work)?;
        self.edge_labels.extend(updates);
        Ok(())
    }

    fn source_place_labels_observed(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        limit: i64,
        mut observe: impl FnMut(LabelBoundary),
    ) -> Result<(), Error> {
        self.validate_source_positioned_selection(view, &[], STAGE, cancellation)?;
        observe(LabelBoundary::Preflight);
        let mut transaction = LabelJournal::new(self, view);
        let mut work = LabelWork::for_stage(cancellation, STAGE, limit)?;
        let result = (|| {
            let obstacles = nodes::place_nodes(transaction.arena, view, &mut work)?;
            let edge_labels = LabelPlacement {
                arena: transaction.arena,
                view,
            }
            .edge_label_plan(obstacles, &mut work)?;
            transaction.arena.edge_labels.extend(edge_labels);
            transaction.completed = true;
            Ok(())
        })();
        observe(LabelBoundary::Work(work.used()));
        result
    }
}

enum LabelBoundary {
    Preflight,
    Work(i64),
}

struct LabelJournal<'a> {
    arena: &'a mut GraphArena,
    nodes: Vec<(usize, PackingDecoration, Option<i8>, Option<i8>)>,
    completed: bool,
}

impl<'a> LabelJournal<'a> {
    fn new(arena: &'a mut GraphArena, view: ViewId) -> Self {
        let nodes = arena
            .view(view)
            .nodes
            .iter()
            .map(|&slot| {
                let state = &arena.node_state[slot];
                (
                    slot,
                    arena.ordered_graph.nodes[slot].packing_decoration,
                    state.source_label_position,
                    state.source_icon_position,
                )
            })
            .collect();
        Self {
            arena,
            nodes,
            completed: false,
        }
    }
}

impl Drop for LabelJournal<'_> {
    fn drop(&mut self) {
        if !self.completed {
            for &(slot, decoration, caption, icon) in &self.nodes {
                self.arena.ordered_graph.nodes[slot].packing_decoration = decoration;
                let state = &mut self.arena.node_state[slot];
                state.source_label_position = caption;
                state.source_icon_position = icon;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct LabelPlacement<'a> {
    arena: &'a GraphArena,
    view: ViewId,
}

impl LabelPlacement<'_> {
    fn route(&self, slot: usize) -> &[Point] {
        self.arena
            .edge_routes
            .get(&slot)
            .map_or(&[][..], |points| points.as_slice())
    }

    fn terminal_obstacles(
        &self,
        placed: &mut Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<(), Error> {
        for &edge in &self.arena.view(self.view).edges {
            work.add(1)?;
            self.terminal_obstacles_for(edge, placed, work)?;
        }
        Ok(())
    }

    fn terminal_obstacles_for(
        &self,
        edge: usize,
        placed: &mut Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<(), Error> {
        if let Some(terminal) = self.arena.edge_endpoint_labels.get(&edge) {
            for (endpoint, size) in terminal.size.iter().enumerate() {
                if size.is_none() {
                    continue;
                }
                for _ in 0..3 {
                    work.add(self.route(edge).len())?;
                }
                let box_value = self
                    .arena
                    .source_terminal_caption_box(edge, endpoint)?
                    .ok_or(Error::InvalidGraph)?;
                work.finish()?;
                placed.push(box_value);
            }
        }
        Ok(())
    }

    fn reserve_positioned_edge_caption(
        &self,
        edge: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<Box, Error> {
        if self
            .arena
            .edge_labels
            .get(&edge)
            .is_some_and(|state| state.anchor.is_some())
        {
            return self.reserve_edge_caption(edge, work);
        }
        for _ in 0..2 {
            work.add(self.route(edge).len())?;
        }
        work.finish()?;
        // The source retains an obstacle row for an unset label, whose nil
        // top-left point makes it geometrically invisible during overlap tests.
        Ok(Box {
            x: f64::INFINITY,
            y: f64::INFINITY,
            width: 0.0,
            height: 0.0,
        })
    }

    fn reserve_edge_caption(&self, slot: usize, work: &mut LabelWork<'_>) -> Result<Box, Error> {
        let measured = self.arena.ordered_graph.edges[slot]
            .label
            .as_ref()
            .ok_or(Error::InvalidGraph)?;
        for _ in 0..2 {
            work.add(self.route(slot).len())?;
        }
        let point = self
            .arena
            .source_route_label_top_left(slot)?
            .ok_or(Error::InvalidGraph)?;
        work.finish()?;
        Ok(Box {
            x: point.x,
            y: point.y,
            width: measured.width,
            height: measured.height,
        })
    }

    fn route_hits(
        &self,
        body: Box,
        routes: impl IntoIterator<Item = usize>,
        padding: f64,
        work: &mut LabelWork<'_>,
    ) -> Result<usize, Error> {
        let mut count = 0;
        for slot in routes {
            work.add(1)?;
            for leg in self.route(slot).windows(2) {
                work.add(1)?;
                count += usize::from(box_overlaps_line(body, leg[0], leg[1], padding));
            }
        }
        Ok(count)
    }
}

fn obstacle_hits(
    body: Box,
    obstacles: &[Box],
    padding: f64,
    partial: bool,
    work: &mut LabelWork<'_>,
) -> Result<usize, Error> {
    let mut count = 0;
    for &obstacle in obstacles {
        work.add(1)?;
        count +=
            usize::from(overlaps(body, obstacle, padding) && !(partial && covers(obstacle, body)));
    }
    Ok(count)
}

fn padded(body: Box, amount: f64) -> Box {
    Box {
        x: body.x - amount,
        y: body.y - amount,
        width: body.width + 2.0 * amount,
        height: body.height + 2.0 * amount,
    }
}

#[cfg(test)]
mod invariants;
#[cfg(test)]
mod tests;
