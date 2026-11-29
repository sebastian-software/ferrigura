// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/handoffs.go.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Deserialize;

use crate::Error;
use crate::layout_graph::source_hierarchy::handoffs::{
    INSIDE_BOTTOM_CENTER, INSIDE_TOP_CENTER, MAX_HANDOFF_ROWS,
};
use crate::layout_graph::source_views::{GraphArena, SourceSeedResult};
use crate::layout_graph::{Direction, Shape};
use crate::limits::Cancellation;
use crate::quality::EVALUATION_LIMIT;

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceHandoffScenario, source_handoff_checkpoint};

#[cfg(test)]
mod tests;

/// Authored D2 attributes not carried by the positioned seed arena.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HandoffSource {
    whole: bool,
    root_rectangle: bool,
    root_direction: Option<Direction>,
    root_explicit_dimensions: bool,
    root_grid: bool,
    nodes: Vec<AuthoredNode>,
    edges: Vec<AuthoredEdge>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AuthoredNode {
    id: i64,
    parent: Option<i64>,
    rectangle: bool,
    fixed_origin: bool,
    near: bool,
    explicit_caption: bool,
    saved_caption: Option<i8>,
    direction: bool,
    grid: bool,
    language: bool,
    opacity: bool,
    z_index: bool,
    explicit_dimensions: bool,
    icon: bool,
    link: bool,
    tooltip: bool,
    border_radius: bool,
    double_border: bool,
    stroke_width: bool,
    shadow: bool,
    three_dee: bool,
    multiple: bool,
}

impl Default for AuthoredNode {
    fn default() -> Self {
        Self {
            id: 0,
            parent: None,
            rectangle: true,
            fixed_origin: false,
            near: false,
            explicit_caption: false,
            saved_caption: None,
            direction: false,
            grid: false,
            language: false,
            opacity: false,
            z_index: false,
            explicit_dimensions: false,
            icon: false,
            link: false,
            tooltip: false,
            border_radius: false,
            double_border: false,
            stroke_width: false,
            shadow: false,
            three_dee: false,
            multiple: false,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AuthoredEdge {
    arrows: [bool; 2],
    arrowheads: bool,
    caption: bool,
    opacity: bool,
    icon: bool,
    link: bool,
    tooltip: bool,
    shadow: bool,
    border_radius: bool,
    z_index: bool,
    stroke_width: Option<String>,
}

impl HandoffSource {
    /// Ferrigura measured flowcharts have no D2 style, caption override, or
    /// partial-layout fields. Their input dimensions are renderer measurements.
    pub(super) fn measured(input: &GraphArena) -> Self {
        let graph = &input.ordered_graph;
        let mut sorted = input.view(input.root()).nodes.clone();
        sorted.sort_by_key(|&slot| graph.nodes[slot].input_index);
        Self {
            whole: true,
            root_rectangle: true,
            root_direction: graph.direction,
            root_explicit_dimensions: false,
            root_grid: false,
            nodes: sorted
                .into_iter()
                .map(|slot| {
                    let node = &graph.nodes[slot];
                    AuthoredNode {
                        id: node.id,
                        parent: node.parent.map(|parent| graph.nodes[parent].id),
                        rectangle: node.shape == Shape::Square,
                        direction: node.direction.is_some(),
                        ..AuthoredNode::default()
                    }
                })
                .collect(),
            edges: input
                .view(input.root())
                .edges
                .iter()
                .map(|&slot| {
                    let edge = &graph.edges[slot];
                    AuthoredEdge {
                        arrows: [edge.source_arrow, edge.target_arrow],
                        caption: edge.label.is_some(),
                        ..AuthoredEdge::default()
                    }
                })
                .collect(),
        }
    }

    fn supports(&self) -> bool {
        let mut roots = self.nodes.iter().filter(|node| node.parent.is_none());
        let (Some(first), Some(second), None) = (roots.next(), roots.next(), roots.next()) else {
            return false;
        };
        if !matches!(
            self.root_direction,
            Some(Direction::Left | Direction::Right)
        ) || !self.root_rectangle
            || self.root_explicit_dimensions
            || self.root_grid
        {
            return false;
        }
        let row_count = |panel: i64| {
            self.nodes
                .iter()
                .filter(|node| node.parent == Some(panel))
                .count()
        };
        let rows = row_count(first.id);
        if !(2..=MAX_HANDOFF_ROWS).contains(&rows)
            || row_count(second.id) != rows
            || self.nodes.len() != 2 + 2 * rows
            || self.edges.len() < rows
            || self.edges.len() > rows * (rows + 1) / 2
            || !self.supports_refinement_styles()
        {
            return false;
        }
        for node in &self.nodes {
            if !node.rectangle
                || node.fixed_origin
                || node.near
                || node.explicit_caption
                || node.direction
                || node.grid
                || node.language
                || node.opacity
                || node.z_index
            {
                return false;
            }
            if node.parent.is_none()
                && (node.explicit_dimensions
                    || node.saved_caption.is_some_and(|position| {
                        !matches!(position, INSIDE_TOP_CENTER | INSIDE_BOTTOM_CENTER)
                    }))
            {
                return false;
            }
        }
        self.edges.iter().all(|edge| {
            edge.arrows[0] != edge.arrows[1] && !edge.arrowheads && !edge.caption && !edge.opacity
        })
    }

    fn supports_refinement_styles(&self) -> bool {
        self.nodes.iter().all(|node| {
            !node.icon
                && !node.link
                && !node.tooltip
                && !node.border_radius
                && !node.double_border
                && !node.stroke_width
                && !node.shadow
                && !node.three_dee
                && !node.multiple
        }) && self.edges.iter().all(|edge| {
            !edge.icon
                && !edge.link
                && !edge.tooltip
                && !edge.shadow
                && !edge.border_radius
                && !edge.z_index
                && edge
                    .stroke_width
                    .as_deref()
                    .is_none_or(|width| width == "2")
        })
    }
}

pub(super) struct HandoffCandidate {
    pub(super) arena: GraphArena,
    pub(super) result: SourceSeedResult,
}

/// Runs the isolated whole-layout trial after selected route refinement.
pub(super) fn consider_handoffs(
    original: &GraphArena,
    incumbent: &GraphArena,
    authored: &HandoffSource,
    cancellation: Cancellation<'_>,
) -> Result<Option<HandoffCandidate>, Error> {
    if !authored.whole || !authored.supports() {
        return Ok(None);
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        build_handoff(original, incumbent, authored, cancellation)
    }));
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    match result {
        Ok(Ok(candidate)) => Ok(candidate),
        Ok(Err(Error::Cancelled)) => Err(Error::Cancelled),
        Ok(Err(_)) | Err(_) => Ok(None),
    }
}

fn build_handoff(
    original: &GraphArena,
    incumbent: &GraphArena,
    authored: &HandoffSource,
    cancellation: Cancellation<'_>,
) -> Result<Option<HandoffCandidate>, Error> {
    let order = authored
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id, index))
        .collect::<HashMap<_, _>>();
    let fixed_titles = authored
        .nodes
        .iter()
        .filter_map(|node| node.saved_caption.map(|_| node.id))
        .collect::<HashSet<_>>();
    let mut candidate = incumbent
        .clone_source_view(incumbent.root(), Some(cancellation))
        .map_err(|error| error.into_layout_error())?;
    let root = candidate.root();
    for &panel in candidate
        .containers(root)
        .get(&None)
        .cloned()
        .unwrap_or_default()
        .iter()
    {
        let node = &mut candidate.ordered_graph.nodes[panel];
        if node.label.is_some() && fixed_titles.contains(&node.id) {
            node.packing_decoration.label_position_fixed = true;
        }
    }
    if !candidate.place_source_handoffs(root, &order, cancellation)? {
        return Ok(None);
    }
    let before = incumbent.source_inspect(
        incumbent.root(),
        cancellation,
        EVALUATION_LIMIT as i64,
        |_| {},
    )?;
    let after = candidate.source_inspect(root, cancellation, EVALUATION_LIMIT as i64, |_| {})?;
    if !after.preserves(&before) || after.route_length >= before.route_length {
        return Ok(None);
    }
    let result = candidate.evaluate_source_seed_result(original, cancellation)?;
    Ok(Some(HandoffCandidate {
        arena: candidate,
        result,
    }))
}
