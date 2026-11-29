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
use crate::node_shape::D2ShapeKind;

pub(super) fn place_nodes(
    arena: &mut GraphArena,
    view: ViewId,
    work: &mut LabelWork<'_>,
) -> Result<Vec<Box>, Error> {
    let (fixed, mut obstacles) = LabelPlacement { arena, view }.initial_obstacles(work)?;
    for index in 0..arena.view(view).nodes.len() {
        work.add(1)?;
        let slot = arena.view(view).nodes[index];
        let placement = LabelPlacement { arena, view };
        let mut search = NodeSearch::new(placement, slot, work)?;
        let tranches = label_position_tranches(search.shape, arena.node_state[slot].is_container);
        let icon = search.place_icon(placement, &tranches, &mut obstacles, work)?;
        if let Some((position, _)) = icon {
            arena.set_decoration_positions(slot, arena.label_position(slot), Some(position));
        }

        let placement = LabelPlacement { arena, view };
        if let Some((position, rect)) =
            search.place_caption(placement, tranches, icon, &obstacles, fixed, work)?
        {
            work.add(1)?;
            obstacles.push(rect);
            arena.set_decoration_positions(slot, Some(position), arena.icon_position(slot));
        }
    }
    Ok(obstacles)
}

impl LabelPlacement<'_> {
    fn initial_obstacles(&self, work: &mut LabelWork<'_>) -> Result<(usize, Vec<Box>), Error> {
        let mut placed = Vec::new();
        let graph = self.arena.view(self.view);
        for &slot in &graph.nodes {
            work.add(1)?;
            let node = &self.arena.ordered_graph.nodes[slot];
            if let Some(label) = &node.label
                && !self.arena.node_state[slot].invisible
                && node.packing_decoration.label_position_fixed
            {
                let position = self.arena.label_position(slot).ok_or(Error::InvalidGraph)?;
                placed.push(
                    self.arena
                        .source_label_host(slot)?
                        .caption_box(position, [label.width, label.height]),
                );
            }
        }
        let fixed = placed.len();
        self.terminal_obstacles(&mut placed, work)?;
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
                placed.push(self.reserve_edge_caption(slot, work)?);
            }
        }
        Ok((fixed, placed))
    }
}

struct NodeSearch {
    slot: usize,
    host: LabelHost,
    shape: D2ShapeKind,
    siblings: Vec<Box>,
    ancestors: Vec<Box>,
}

impl NodeSearch {
    fn new(
        placement: LabelPlacement<'_>,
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
                    siblings.push(arena.node_box(sibling)?.ok_or(Error::InvalidGraph)?);
                }
            }
        }
        if arena.node_state[slot].is_container
            && let Some(children) = containers.get(&Some(slot))
        {
            for &child in children {
                work.add(1)?;
                siblings.push(arena.node_box(child)?.ok_or(Error::InvalidGraph)?);
            }
        }

        let mut ancestors = Vec::new();
        let mut current = Some(slot);
        while let Some(ancestor) = current {
            if ancestors.len() >= MAX_TOPOLOGY_DEPTH {
                return Err(Error::WorkLimit);
            }
            work.add(1)?;
            ancestors.push(arena.node_box(ancestor)?.ok_or(Error::InvalidGraph)?);
            current = arena.owning_container(ancestor);
        }

        Ok(Self {
            slot,
            host: arena.source_label_host(slot)?,
            shape: arena.source_shape_kind(slot),
            siblings,
            ancestors,
        })
    }

    fn place_icon(
        &self,
        placement: LabelPlacement<'_>,
        tranches: &[Vec<i8>; 4],
        obstacles: &mut Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<Option<(i8, Box)>, Error> {
        let arena = placement.arena;
        if self.shape == D2ShapeKind::Image {
            return Ok(None);
        }
        let Some(previous) = arena.icon_position(self.slot) else {
            return Ok(None);
        };
        let node = &arena.ordered_graph.nodes[self.slot];
        let best = if node.packing_decoration.icon_position_fixed {
            (previous, self.host.icon_box(previous))
        } else {
            self.best_icon(
                placement,
                tranches.iter().flatten().copied(),
                obstacles,
                work,
            )?
        };
        work.add(1)?;
        obstacles.push(best.1);
        Ok(Some(best))
    }

    fn place_caption(
        &mut self,
        placement: LabelPlacement<'_>,
        tranches: [Vec<i8>; 4],
        icon: Option<(i8, Box)>,
        obstacles: &[Box],
        fixed: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<Option<(i8, Box)>, Error> {
        let arena = placement.arena;
        let node = &arena.ordered_graph.nodes[self.slot];
        if node.packing_decoration.label_position_fixed {
            return Ok(None);
        }
        let Some(label) = &node.label else {
            return Ok(None);
        };
        if let Some((_, rect)) = icon {
            self.siblings.push(rect);
        }
        let fixed = if node.parent.is_some() && arena.has_wide_caption_with_fixed_icon(self.slot) {
            fixed
        } else {
            0
        };
        self.best_caption(
            placement,
            tranches,
            icon,
            [label.width, label.height],
            (obstacles, fixed),
            work,
        )
        .map(Some)
    }

    fn best_icon(
        &self,
        placement: LabelPlacement<'_>,
        ordered_positions: impl IntoIterator<Item = i8>,
        placed: &[Box],
        work: &mut LabelWork<'_>,
    ) -> Result<(i8, Box), Error> {
        let mut best = None;
        let mut best_score = usize::MAX;
        let graph = placement.arena.view(placement.view);
        for position in ordered_positions {
            work.add(1)?;
            let rect = self.host.icon_box(position);
            let nodes = obstacle_hits(rect, &self.siblings, 0.0, false, work)?;
            let edges = placement.route_hits(rect, graph.edges.iter().copied(), 0.0, work)?;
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
        placement: LabelPlacement<'_>,
        tranches: [Vec<i8>; 4],
        icon: Option<(i8, Box)>,
        size: [f64; 2],
        (obstacles, fixed): (&[Box], usize),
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
                let score = self.caption_score(placement, rect, obstacles, fixed, work)?;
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
                    let score = self.caption_score(placement, enlarged, obstacles, 0, work)?;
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
        placement: LabelPlacement<'_>,
        rect: Box,
        obstacles: &[Box],
        fixed: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<usize, Error> {
        let siblings = obstacle_hits(rect, &self.siblings, PADDING, false, work)?;
        let ancestors = obstacle_hits(rect, &self.ancestors, PADDING, true, work)?;
        let edges = placement.route_hits(
            rect,
            placement.arena.view(placement.view).edges.iter().copied(),
            PADDING - 1.0,
            work,
        )?;
        let fixed_labels = obstacle_hits(rect, &obstacles[..fixed], 0.0, false, work)?;
        let labels = obstacle_hits(rect, &obstacles[fixed..], PADDING, false, work)?;
        Ok(siblings + ancestors + edges + 2 * (fixed_labels + labels))
    }
}
