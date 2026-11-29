// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/centered_branches.go and internal/hierarchy/centered_branches.go.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{GraphArena, SourceSeedResult, decorations::INSIDE_MIDDLE_CENTER};
use crate::layout_graph::Direction;
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;
use crate::quality::EVALUATION_LIMIT;
use crate::{Error, Point};

mod layout;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
use layout::{BranchBlock, BranchLayout, BranchNode, midpoint};

const MAX_BRANCH_NODES: usize = 64;
const MAX_GRAPH_SIZE: f64 = 30_000.0;
const INSPECTION_LIMIT: i64 = EVALUATION_LIMIT as i64;

impl GraphArena {
    /// Tests the optional centered-branch trial against the selected incumbent.
    /// `authored_eligible` also covers D2-only root sizing, grids and styling.
    pub(crate) fn consider_source_centered_branches(
        &self,
        original: &Self,
        authored_eligible: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<Option<(Self, SourceSeedResult)>, Error> {
        let authored = original.view(original.root());
        if !authored_eligible
            || authored.nodes.len() > MAX_BRANCH_NODES
            || authored.edges.len() < authored.nodes.len()
            || authored.edges.is_empty()
            || authored.nodes.iter().any(|&node| {
                original.ordered_graph.nodes[node].fixed_top_left.is_some()
                    || !original.node_state[node].nears.is_empty()
            })
        {
            return Ok(None);
        }

        let attempt = catch_unwind(AssertUnwindSafe(|| {
            let Some(candidate) = self.source_centered_branch_candidate(cancellation)? else {
                return Ok(None);
            };
            let after = candidate.source_inspect(
                candidate.root(),
                cancellation,
                INSPECTION_LIMIT,
                |_| {},
            )?;
            if after.node_overlaps != 0
                || after.route_obstructions != 0
                || after.interior_crossings != 0
                || after.text_occlusions != 0
            {
                return Ok(None);
            }
            let before =
                self.source_inspect(self.root(), cancellation, INSPECTION_LIMIT, |_| {})?;
            if after.crossings > before.crossings || after.route_length > before.route_length {
                return Ok(None);
            }
            let result = candidate.evaluate_source_seed_result(original, cancellation)?;
            Ok(Some((candidate, result)))
        }));
        check(cancellation)?;
        match attempt {
            Ok(Ok(proposal)) => Ok(proposal),
            Ok(Err(Error::Cancelled)) => Err(Error::Cancelled),
            Ok(Err(_)) | Err(_) => Ok(None),
        }
    }

    fn source_centered_branch_candidate(
        &self,
        cancellation: Cancellation<'_>,
    ) -> Result<Option<Self>, Error> {
        let view = self.root();
        let graph = self.view(view);
        let node_count = graph.nodes.len();
        if graph.is_root_hierarchy
            || !(5..=MAX_BRANCH_NODES).contains(&node_count)
            || !(node_count..=2 * node_count).contains(&graph.edges.len())
        {
            return Ok(None);
        }
        let direction = self.directions(view).get(&None).copied();
        let axes = BranchAxes::new(direction);
        let mut node_indices = HashMap::with_capacity(node_count);
        let mut nodes = Vec::with_capacity(node_count);
        for &slot in &graph.nodes {
            let Some(node) = self.source_branch_body(slot, axes)? else {
                return Ok(None);
            };
            node_indices.insert(self.ordered_graph.nodes[slot].id, nodes.len());
            nodes.push(node);
        }
        for &slot in &graph.edges {
            let edge = &self.ordered_graph.edges[slot];
            if self.source_branch_edge_excluded(slot) {
                return Ok(None);
            }
            let from = index(self, &node_indices, edge.from)?;
            let to = index(self, &node_indices, edge.to)?;
            if direction.is_none() && nodes[to].old_depth() < nodes[from].old_end()
                || nodes[from].next.len() == 3
                || nodes[to].incoming == 3
                || nodes[from].next.contains(&to)
            {
                return Ok(None);
            }
            nodes[from].next.push(to);
            nodes[to].incoming += 1;
        }
        let Some(block) = BranchLayout::compose(&mut nodes, node_indices.len()) else {
            return Ok(None);
        };
        let mut candidate = self
            .clone_source_view(view, Some(cancellation))
            .map_err(super::clone::CloneError::into_layout_error)?;
        if !candidate.install_branch_geometry(&node_indices, &nodes, &block, axes)? {
            return Ok(None);
        }
        check(cancellation)?;
        Ok(Some(candidate))
    }

    fn source_branch_body(
        &self,
        slot: usize,
        axes: BranchAxes,
    ) -> Result<Option<BranchNode>, Error> {
        let node = &self.ordered_graph.nodes[slot];
        let state = &self.node_state[slot];
        if node.parent.is_some()
            || state.is_container
            || node.fixed_top_left.is_some()
            || !state.nears.is_empty()
            || self.icon_position(slot).is_some()
            || state.source_shape_is_unset
            || !matches!(
                self.source_shape_kind(slot),
                D2ShapeKind::Square | D2ShapeKind::RealSquare
            )
            || node.packing_decoration.is_3d
            || node.packing_decoration.is_multiple
            || state.invisible
            || node.label.as_ref().is_some_and(|label| {
                self.label_position(slot) != Some(INSIDE_MIDDLE_CENTER)
                    || label.width > node.width
                    || label.height > node.height
            })
        {
            return Ok(None);
        }
        let origin = state.top_left.ok_or(Error::InvalidGraph)?;
        let (across, along) = axes.coordinates(origin.x, origin.y);
        let (cross_size, depth_size) = axes.coordinates(node.width, node.height);
        if cross_size < 2.0 {
            return Ok(None);
        }
        let old_depth = if axes.reverse {
            -along - depth_size
        } else {
            along
        };
        Ok(Some(BranchNode::new(
            cross_size,
            depth_size,
            midpoint(across, cross_size),
            old_depth,
        )))
    }

    fn source_branch_edge_excluded(&self, slot: usize) -> bool {
        let edge = &self.ordered_graph.edges[slot];
        // Measured edges carry boolean arrow flags. The D2 adapter translates
        // explicit arrow kinds to the parallel arena map when they are known.
        let directed_triangle = self
            .edge_arrowheads
            .get(&slot)
            .map_or(!edge.source_arrow && edge.target_arrow, |heads| {
                matches!(heads[0].as_str(), "" | "none") && heads[1] == "triangle"
            });
        !directed_triangle
            || self
                .sequence_edge_facts
                .get(&slot)
                .is_some_and(|facts| facts.invisible)
            || edge.is_curve
            || edge.label.is_some()
            || self.source_has_route_captions(slot)
    }

    fn install_branch_geometry(
        &mut self,
        indices: &HashMap<i64, usize>,
        nodes: &[BranchNode],
        block: &BranchBlock,
        axes: BranchAxes,
    ) -> Result<bool, Error> {
        let root = self.root();
        let point = |cross, depth| axes.point(block, cross, depth);
        for &slot in &self.views[root.0].nodes {
            let n = &nodes[index(self, indices, slot)?];
            let depth = if axes.reverse { n.end() } else { n.depth };
            let state = &mut self.node_state[slot];
            state.top_left = Some(point(n.left(), depth));
            state.position_identity = state.position_identity.wrapping_add(1);
        }
        for &slot in &self.views[root.0].edges {
            let edge = &self.ordered_graph.edges[slot];
            let a = &nodes[index(self, indices, edge.from)?];
            let b = &nodes[index(self, indices, edge.to)?];
            let Some(route) = a.route_to(b, point) else {
                return Ok(false);
            };
            self.edge_routes.insert(slot, route);
        }
        Ok(true)
    }
}

fn index(arena: &GraphArena, indices: &HashMap<i64, usize>, slot: usize) -> Result<usize, Error> {
    indices
        .get(&arena.ordered_graph.nodes[slot].id)
        .copied()
        .ok_or(Error::InvalidGraph)
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct BranchAxes {
    horizontal: bool,
    reverse: bool,
}

impl BranchAxes {
    fn new(direction: Option<Direction>) -> Self {
        Self {
            horizontal: matches!(direction, Some(Direction::Left | Direction::Right)),
            reverse: matches!(direction, Some(Direction::Top | Direction::Left)),
        }
    }

    fn coordinates(self, a: f64, b: f64) -> (f64, f64) {
        if self.horizontal { (b, a) } else { (a, b) }
    }

    fn point(self, block: &BranchBlock, cross: f64, depth: f64) -> Point {
        let cross = cross - block.left;
        let depth = if self.reverse {
            block.height - depth
        } else {
            depth
        };
        let (x, y) = self.coordinates(cross, depth);
        Point { x, y }
    }
}
