// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/placement.go (Place's node and icon pass).

use super::*;
use crate::layout_graph::source_views::{
    decorations::outside_position,
    label_geometry::{
        LabelHost,
        preferences::{label_position_tier, label_position_tranches},
    },
};
use crate::limits::MAX_TOPOLOGY_DEPTH;
use crate::ovg_seed::D2ShapeKind;

pub(super) struct NodeLabelPlan {
    pub(super) placed: Vec<Box>,
    pub(super) updates: Vec<(usize, NodeLabelPositions)>,
}

#[derive(Default)]
pub(super) struct NodeLabelPositions {
    pub(super) caption: Option<i8>,
    pub(super) icon: Option<i8>,
}

impl LabelPlacement<'_> {
    pub(super) fn node_label_plan(&self, work: &mut LabelWork<'_>) -> Result<NodeLabelPlan, Error> {
        let mut plan = NodeLabelPlan {
            placed: Vec::new(),
            updates: Vec::new(),
        };
        let graph = self.arena.view(self.view);
        for &slot in &graph.nodes {
            work.add(1)?;
            let node = &self.arena.ordered_graph.nodes[slot];
            if let Some(label) = &node.label
                && !self.arena.node_state[slot].invisible
                && node.packing_decoration.label_position_fixed
            {
                let position = self.arena.label_position(slot).ok_or(Error::InvalidGraph)?;
                plan.placed.push(
                    self.arena
                        .source_label_host(slot)?
                        .caption_box(position, [label.width, label.height]),
                );
            }
        }
        let fixed = plan.placed.len();
        self.terminal_obstacles(&mut plan.placed, work)?;
        for &slot in &graph.edges {
            work.add(1)?;
            let edge = &self.arena.ordered_graph.edges[slot];
            if edge.label.is_some()
                && (edge.from == edge.to
                    || self
                        .arena
                        .edge_labels
                        .get(&slot)
                        .is_some_and(|label| label.fixed))
            {
                plan.placed.push(self.reserve_edge_caption(slot, work)?);
            }
        }
        for &slot in &graph.nodes {
            work.add(1)?;
            let state = NodeSearch::new(self, slot, work)?;
            let positions = state.place(fixed, &mut plan.placed, work)?;
            plan.updates.push((slot, positions));
        }
        Ok(plan)
    }
}

struct NodeSearch<'a, 'graph> {
    placement: &'a LabelPlacement<'graph>,
    slot: usize,
    host: LabelHost,
    shape: D2ShapeKind,
    siblings: Vec<Box>,
    ancestors: Vec<Box>,
}

impl<'a, 'graph> NodeSearch<'a, 'graph> {
    fn new(
        placement: &'a LabelPlacement<'graph>,
        slot: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<Self, Error> {
        let arena = placement.arena;
        let parent = arena.ordered_graph.nodes[slot].parent;
        let containers = arena.containers(placement.view);
        let mut siblings = Vec::new();
        if let Some(members) = containers.get(&parent) {
            for &sibling in members {
                work.add(1)?;
                if sibling != slot {
                    siblings.push(arena.source_label_host(sibling)?.outer);
                }
            }
        }
        if arena.node_state[slot].is_container
            && let Some(children) = containers.get(&Some(slot))
        {
            for &child in children {
                work.add(1)?;
                siblings.push(arena.source_label_host(child)?.outer);
            }
        }

        let mut ancestors = Vec::new();
        let mut current = Some(slot);
        while let Some(ancestor) = current {
            if ancestors.len() >= MAX_TOPOLOGY_DEPTH {
                return Err(Error::WorkLimit);
            }
            work.add(1)?;
            ancestors.push(arena.source_label_host(ancestor)?.outer);
            current = arena.owning_container(ancestor);
        }

        Ok(Self {
            placement,
            slot,
            host: arena.source_label_host(slot)?,
            shape: arena.source_shape_kind(slot),
            siblings,
            ancestors,
        })
    }

    fn place(
        mut self,
        fixed: usize,
        obstacles: &mut Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<NodeLabelPositions, Error> {
        let arena = self.placement.arena;
        let node = &arena.ordered_graph.nodes[self.slot];
        let tranches =
            label_position_tranches(self.shape, arena.node_state[self.slot].is_container);
        let icon = if self.shape == D2ShapeKind::Image {
            None
        } else if let Some(previous) = arena.icon_position(self.slot) {
            let best = if node.packing_decoration.icon_position_fixed {
                (previous, self.host.icon_box(previous))
            } else {
                self.best_icon(tranches.iter().flatten().copied(), obstacles, work)?
            };
            work.add(1)?;
            obstacles.push(best.1);
            Some(best)
        } else {
            None
        };
        let mut result = NodeLabelPositions {
            caption: None,
            icon: icon.map(|entry| entry.0),
        };
        if node.packing_decoration.label_position_fixed {
            return Ok(result);
        }
        let Some(label) = &node.label else {
            return Ok(result);
        };
        if let Some((_, rect)) = icon {
            self.siblings.push(rect);
        }
        let fixed_for_caption =
            if node.parent.is_some() && arena.has_wide_caption_with_fixed_icon(self.slot) {
                fixed
            } else {
                0
            };
        let (position, rect) = self.best_caption(
            tranches,
            icon,
            [label.width, label.height],
            obstacles,
            fixed_for_caption,
            work,
        )?;
        work.add(1)?;
        obstacles.push(rect);
        result.caption = Some(position);
        Ok(result)
    }

    fn best_icon(
        &self,
        ordered_positions: impl IntoIterator<Item = i8>,
        placed: &[Box],
        work: &mut LabelWork<'_>,
    ) -> Result<(i8, Box), Error> {
        let mut best = None;
        let mut best_score = usize::MAX;
        let graph = self.placement.arena.view(self.placement.view);
        for position in ordered_positions {
            work.add(1)?;
            let rect = self.host.icon_box(position);
            let nodes = obstacle_hits(rect, &self.siblings, 0.0, false, work)?;
            let edges = self
                .placement
                .route_hits(rect, graph.edges.iter().copied(), 0.0, work)?;
            let labels = obstacle_hits(rect, placed, 0.0, false, work)?;
            let score = nodes + edges + 2 * labels;
            if score < best_score {
                best = Some((position, rect));
                best_score = score;
                if score == 0 {
                    break;
                }
            }
        }
        best.ok_or(Error::InvalidGraph)
    }

    fn best_caption(
        &self,
        tranches: [Vec<i8>; 4],
        icon: Option<(i8, Box)>,
        size: [f64; 2],
        obstacles: &[Box],
        fixed: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<(i8, Box), Error> {
        let mut best = icon.map(|(_, bounds)| (0, bounds));
        let mut best_score = usize::MAX;
        let icon_position = icon.map_or(0, |(position, _)| position);
        for tranche in tranches {
            work.add(1)?;
            let mut tied = Vec::new();
            for position in tranche {
                work.add(1)?;
                if position == icon_position {
                    continue;
                }
                let Some(rect) = self.caption_candidate(position, size) else {
                    continue;
                };
                let score = self.caption_score(rect, obstacles, fixed, work)?;
                if score < best_score {
                    best = Some((position, rect));
                    best_score = score;
                    tied.clear();
                    if outside_position(position) {
                        tied.push((position, rect));
                    }
                } else if score == best_score
                    && let Some((best_position, _)) = best
                    && outside_position(position)
                    && outside_position(best_position)
                    && label_position_tier(self.shape, position)
                        == label_position_tier(self.shape, best_position)
                {
                    tied.push((position, rect));
                }
            }
            if tied.len() > 1 {
                let mut minimum = usize::MAX;
                for (position, rect) in tied {
                    work.add(1)?;
                    let Some(enlarged) =
                        self.caption_candidate(position, size.map(|value| 2.0 * value))
                    else {
                        continue;
                    };
                    let score = self.caption_score(enlarged, obstacles, 0, work)?;
                    if score < minimum {
                        best = Some((position, rect));
                        minimum = score;
                    }
                }
            }
        }
        best.ok_or(Error::InvalidGraph)
    }

    fn caption_candidate(&self, position: i8, size: [f64; 2]) -> Option<Box> {
        let rect = self.host.caption_box(position, size);
        if outside_position(position) {
            return Some(rect);
        }
        let rect = padded(rect, PADDING);
        covers(self.host.inner, rect).then(|| padded(rect, -PADDING))
    }

    fn caption_score(
        &self,
        rect: Box,
        obstacles: &[Box],
        fixed: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<usize, Error> {
        let siblings = obstacle_hits(rect, &self.siblings, PADDING, false, work)?;
        let ancestors = obstacle_hits(rect, &self.ancestors, PADDING, true, work)?;
        let edges = self.placement.route_hits(
            rect,
            self.placement
                .arena
                .view(self.placement.view)
                .edges
                .iter()
                .copied(),
            PADDING - 1.0,
            work,
        )?;
        let fixed_labels = obstacle_hits(rect, &obstacles[..fixed], 0.0, false, work)?;
        let labels = obstacle_hits(rect, &obstacles[fixed..], PADDING, false, work)?;
        Ok(siblings + ancestors + edges + 2 * (fixed_labels + labels))
    }
}
