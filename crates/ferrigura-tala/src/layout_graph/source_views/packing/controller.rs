// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{binpack,candidate_order}.go.

use std::collections::{HashMap, HashSet};

use super::super::{PlacementCandidate, PlacementTransactionOptions};
use super::candidates::point_in_packed_hierarchy;
use super::routed::{MovableSides, OriginalRoutes};
use super::score::{PackingFrame, PackingScore};
use super::{Error, GraphArena, NODE_GAP, ViewId, WorkGuard, finish, step};
use crate::Point;
use crate::layout_graph::geometry::go_min;
use crate::limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS, WorkError};

const STAGE: &str = "BinPack";
const TEMPORARY_OFFSET: Point = Point {
    x: 100_000.,
    y: 100_000.,
};

impl GraphArena {
    /// Executes the first BinPack pipeline stage, while routes are still unset.
    pub(crate) fn source_bin_pack_before_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = WorkGuard::new(cancellation, STAGE, MAX_BIN_PACK_WORK_UNITS)
            .map_err(WorkError::into_layout_error)?;
        self.source_bin_pack_no_routes_atomic(view, cancellation, &mut work)
    }

    /// Executes the second BinPack pipeline stage with the live route inventory.
    pub(crate) fn source_bin_pack_after_routing(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = WorkGuard::new(cancellation, STAGE, MAX_BIN_PACK_WORK_UNITS)
            .map_err(WorkError::into_layout_error)?;
        self.source_bin_pack_routed_atomic(view, None, cancellation, &mut work)
    }

    pub(super) fn source_bin_pack_routed_atomic(
        &mut self,
        view: ViewId,
        root: Option<usize>,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        self.source_bin_pack_routed_atomic_with_order(view, root, cancellation, true, work)
    }

    pub(super) fn source_bin_pack_routed_atomic_with_order(
        &mut self,
        view: ViewId,
        root: Option<usize>,
        cancellation: Cancellation<'_>,
        order_candidates: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        self.geometry_transaction(view, work, |arena, work| {
            let stage = Packing {
                view,
                cancellation,
                allow_routes: true,
                order_candidates,
            };
            stage.pack_guarded(arena, root, work)?;
            finish(work)
        })
    }

    pub(super) fn source_bin_pack_no_routes_atomic(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        self.geometry_transaction(view, work, |arena, work| {
            let stage = Packing {
                view,
                cancellation,
                allow_routes: false,
                order_candidates: true,
            };
            stage.pack_guarded(arena, None, work)?;
            finish(work)
        })
    }
}

struct Packing<'a> {
    view: ViewId,
    cancellation: Cancellation<'a>,
    allow_routes: bool,
    order_candidates: bool,
}

impl Packing<'_> {
    fn pack_guarded(
        &self,
        arena: &mut GraphArena,
        root: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        let inventory = arena.source_packing_inventory(self.view, root, work)?;
        let routed = inventory.routes_placed;
        if routed && !self.allow_routes {
            return Err(Error::InvalidGraph);
        }
        let children = arena
            .containers(self.view)
            .get(&root)
            .cloned()
            .unwrap_or_default();
        for &child in &children {
            step(work)?;
            if arena.node_state[child].is_container {
                self.pack_guarded(arena, Some(child), work)?;
            }
        }
        let components = arena.source_packing_components(self.view, root, routed, work)?;
        if components.movable.is_empty() {
            return step(work);
        }

        let mut packed = components.crossing;
        if !components.fixed.is_empty() {
            packed.push(components.fixed);
        }
        let mut moving = components.movable.as_slice();
        let root_origin = arena.packing_root_origin(self.view, root, &moving[0], work)?;
        let frame = PackingFrame::new(arena, self.view, root, &children, work)?;
        let original_score = frame.score(arena, &children, work)?;
        let mut saved = Positions::default();
        let mut saved_routes = OriginalRoutes::default();
        for group in moving {
            step(work)?;
            for &node in group {
                step(work)?;
                saved.record(arena, node)?;
                translate(arena, node, TEMPORARY_OFFSET)?;
                if routed {
                    saved_routes.record(arena, node, work)?;
                }
            }
        }
        if packed.is_empty() {
            let first = &moving[0];
            let [origin, _] = arena.packing_bounds(first, false, work)?;
            translate_rows(arena, first, offset(root_origin, origin), work)?;
            if routed {
                arena.append_rigid_route_motion(first, &saved, work)?;
            }
            packed.push(first.clone());
            moving = &moving[1..];
        }
        step(work)?;

        let mut placed_children = Vec::new();
        let mut placed_segments = Vec::new();
        let sides = if routed {
            let mut edges = PackingEdges::default();
            for group in &packed {
                step(work)?;
                self.collect_routed_edges(arena, root, group, &mut edges, work)?;
            }
            self.append_routed_segments(arena, &edges.ordered, &mut placed_segments, work)?;
            for group in &packed {
                step(work)?;
                retain_raw_children(arena, root, group, &mut placed_children, work)?;
            }
            arena.packing_movable_route_sides(root, work)?
        } else {
            for group in &packed {
                step(work)?;
                retain_raw_children(arena, root, group, &mut placed_children, work)?;
                self.append_estimates(arena, root, group, moving, &mut placed_segments, work)?;
            }
            MovableSides::default()
        };

        let mut occupied = HashSet::new();
        let mut failed = false;
        while let Some((group, remaining)) = moving.split_first() {
            step(work)?;
            let boxes = arena.packing_hierarchy_boxes(&packed, work)?;
            let mut candidates = CandidatePoints::new(root_origin);
            let mut min = Point {
                x: f64::INFINITY,
                y: f64::INFINITY,
            };
            for packed_group in &packed {
                step(work)?;
                let [current, _] = arena.packing_bounds(packed_group, false, work)?;
                min.x = go_min(min.x, current.x);
                min.y = go_min(min.y, current.y);
                let consider_within = arena.node_state[packed_group[0]].hierarchy.is_none();
                for point in arena.packing_placement_candidates(
                    packed_group,
                    root,
                    consider_within,
                    routed,
                    work,
                )? {
                    step(work)?;
                    if !occupied.contains(&point_key(point))
                        && !point_in_packed_hierarchy(&boxes, point, work)?
                    {
                        candidates.insert(point);
                    }
                }
            }

            let [fixed_min, fixed_max] = arena.packing_bounds(group, true, work)?;
            let [height, width] = [fixed_max.y - fixed_min.y, fixed_max.x - fixed_min.x];
            let [left, top] = [min.x - width - NODE_GAP, min.y - height - NODE_GAP];
            if sides.top {
                candidates.points.push(Point { x: min.x, y: top });
            }
            if sides.left {
                candidates.points.push(Point { x: left, y: min.y });
            }
            if sides.top && sides.left {
                candidates.points.push(Point { x: left, y: top });
            }

            let mut transaction = arena.begin_placement_transaction_with_routes(
                self.view,
                PlacementTransactionOptions {
                    ignore_container_escape: true,
                    ..PlacementTransactionOptions::default()
                },
                routed,
                work,
            )?;
            let [origin, _] = arena.packing_bounds(group, false, work)?;
            let mut scored_nodes = Vec::with_capacity(placed_children.len() + group.len());
            for &node in placed_children.iter().chain(group) {
                step(work)?;
                scored_nodes.push(node);
            }
            let scoring = frame.for_candidates(arena, &placed_children, group, root, work)?;
            for node in group {
                step(work)?;
                candidates.insert(saved.points[node]);
            }
            let gaps = arena.packing_smallest_deltas(&packed, work)?;
            let trial = Trial {
                group,
                origin,
                root,
                scored_nodes: &scored_nodes,
                scoring: &scoring,
                packed: &packed,
                segments: &placed_segments,
                gaps,
                boxes: &boxes,
                routed,
            };
            let ordered =
                self.preorder_trials(arena, &transaction, &trial, &candidates.points, work)?;
            let mut best = None;
            let mut ordered_complete = ordered.is_some();
            if let Some(ordered) = ordered {
                for (index, score) in ordered {
                    step(work)?;
                    let point = candidates.points[index];
                    if let Some(verified) =
                        self.evaluate(arena, &mut transaction, &trial, point, work)?
                    {
                        if verified != score {
                            ordered_complete = false;
                        } else {
                            best = Some(point);
                        }
                        break;
                    }
                }
            }
            if !ordered_complete {
                let mut best_score = PackingScore::WORST;
                for point in candidates.points {
                    step(work)?;
                    if let Some(score) =
                        self.evaluate(arena, &mut transaction, &trial, point, work)?
                        && score.usable()
                        && score.compare(best_score).is_lt()
                    {
                        best = Some(point);
                        best_score = score;
                    }
                }
            }
            step(work)?;
            let Some(best) = best else {
                failed = true;
                break;
            };

            let committed = transaction.commit(arena, self.cancellation, work, |arena, work| {
                translate_rows(arena, group, offset(best, origin), work)?;
                if routed {
                    arena.append_rigid_route_motion(group, &saved, work)?;
                }
                Ok(PlacementCandidate::Accepted)
            });
            match committed {
                Ok(PlacementCandidate::Accepted) => {}
                other => {
                    step(work)?;
                    other?;
                    return Err(Error::InvalidGraph);
                }
            }
            occupied.insert(point_key(best));
            for &node in group {
                step(work)?;
                placed_children.push(node);
            }
            packed.push(group.clone());
            moving = remaining;
            if routed {
                arena.packing_smallest_deltas(remaining, work)?;
                let mut edges = PackingEdges::default();
                self.collect_routed_edges(arena, root, group, &mut edges, work)?;
                self.append_routed_segments(arena, &edges.ordered, &mut placed_segments, work)?;
            } else {
                self.append_estimates(arena, root, group, remaining, &mut placed_segments, work)?;
            }
        }

        step(work)?;
        let after = if failed {
            PackingScore::WORST
        } else {
            frame.score(arena, &children, work)?
        };
        let worsened = original_score.compare(after).is_lt();
        if !failed && routed && root.is_some() && !worsened {
            failed =
                saved_routes.packed_leaves_block_fixed_routes(arena, self.view, &saved, work)?;
        }
        if failed || worsened {
            saved.restore(arena, work)?;
            arena.sync_rejected_packing_groups(self.view, work)?;
            failed = true;
        } else if let Some(root) = root
            && arena.node_state[root].cluster.is_none()
        {
            let routed_frame = routed.then_some((&inventory.incident_routes[..], sides));
            failed = arena.packing_finalize_frame(
                self.view,
                root,
                &children,
                &mut saved,
                routed_frame,
                work,
            )?;
        }
        if failed {
            saved_routes.restore(arena, work)?;
        }
        finish(work)
    }

    fn collect_routed_edges(
        &self,
        arena: &GraphArena,
        root: Option<usize>,
        nodes: &[usize],
        edges: &mut PackingEdges,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        for &node in nodes {
            step(work)?;
            if root == Some(node) || !arena.source_packing_descends_from(node, root, work)? {
                continue;
            }
            for &slot in &arena.ordered_graph.nodes[node].incident_edges {
                step(work)?;
                if edges.seen.insert(slot) {
                    edges.ordered.push(slot);
                }
            }
        }
        Ok(())
    }

    fn append_routed_segments(
        &self,
        arena: &GraphArena,
        edges: &[usize],
        target: &mut Vec<[Point; 2]>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let horizontal = arena.packing_routed_segments(edges, true, work)?;
        let vertical = arena.packing_routed_segments(edges, false, work)?;
        for segment in horizontal.into_iter().chain(vertical) {
            step(work)?;
            target.push(segment);
        }
        Ok(())
    }

    fn append_estimates(
        &self,
        arena: &GraphArena,
        root: Option<usize>,
        nodes: &[usize],
        pending: &[Vec<usize>],
        segments: &mut Vec<[Point; 2]>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let gaps = arena.packing_smallest_deltas(pending, work)?;
        let mut filtered = Vec::new();
        for &node in nodes {
            step(work)?;
            if root != Some(node) && arena.source_packing_descends_from(node, root, work)? {
                filtered.push(node);
            }
        }
        for segment in arena.packing_estimate_routes(self.view, &filtered, gaps, work)? {
            step(work)?;
            segments.push(segment);
        }
        Ok(())
    }

    fn preorder_trials(
        &self,
        arena: &mut GraphArena,
        transaction: &super::super::snapshot::placement_transaction::PlacementTransaction,
        trial: &Trial<'_>,
        candidates: &[Point],
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Vec<(usize, PackingScore)>>, Error> {
        if !self.order_candidates
            || !arena.clusters(self.view).is_empty()
            || !arena.sequences(self.view).is_empty()
            || trial
                .group
                .iter()
                .any(|&node| arena.node_state[node].top_left.is_none())
        {
            return Ok(None);
        }
        let mut scored = Vec::new();
        let positions = trial
            .group
            .iter()
            .map(|&node| arena.node_state[node].top_left.unwrap())
            .collect::<Vec<_>>();
        let mut translated = Vec::with_capacity(positions.len());
        for (index, &point) in candidates.iter().enumerate() {
            step(work)?;
            let delta = offset(point, trial.origin);
            translated.clear();
            translated.extend(positions.iter().map(|p| Point {
                x: p.x + delta.x,
                y: p.y + delta.y,
            }));
            if transaction.placement_rejected(arena, trial.group, &translated) {
                continue;
            }
            for &node in trial.group {
                translate(arena, node, delta)?;
            }
            let score = trial.scoring.score(arena, trial.scored_nodes, work);
            for (&node, &position) in trial.group.iter().zip(&positions) {
                arena.node_state[node].top_left = Some(position);
            }
            let score = score?;
            if score.usable() {
                scored.push((index, score));
            }
        }
        scored.sort_by(|(_, a), (_, b)| a.compare(*b));
        Ok(Some(scored))
    }

    fn evaluate(
        &self,
        arena: &mut GraphArena,
        transaction: &mut super::super::snapshot::placement_transaction::PlacementTransaction,
        trial: &Trial<'_>,
        point: Point,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<PackingScore>, Error> {
        let committed = transaction.commit(arena, self.cancellation, work, |arena, work| {
            translate_rows(arena, trial.group, offset(point, trial.origin), work)?;
            Ok(PlacementCandidate::Accepted)
        });
        match committed {
            Ok(PlacementCandidate::Rejected) => return Ok(None),
            Err(error) => {
                step(work)?;
                return Err(error);
            }
            Ok(PlacementCandidate::Accepted) => {}
        }
        let result = (|| {
            if let Some(root) = trial.root {
                let mut within = Vec::new();
                for &node in trial.scored_nodes {
                    step(work)?;
                    if arena.ordered_graph.nodes[node].parent == Some(root) {
                        within.push(node);
                    }
                }
                let [min, max] = arena.packing_bounds(&within, false, work)?;
                let frame = arena
                    .source_shape_kind(root)
                    .rounded_inner_box(arena.packing_body(root)?);
                if max.x - min.x > frame.width || max.y - min.y > frame.height {
                    return Ok(None);
                }
            }
            if !trial.routed {
                for &node in trial.group {
                    let [min, max] = arena.packing_body_bounds(node, work)?;
                    let start_inside = point_in_packed_hierarchy(trial.boxes, min, work)?;
                    let end_inside = point_in_packed_hierarchy(trial.boxes, max, work)?;
                    if start_inside || end_inside {
                        return Ok(None);
                    }
                }
            }
            if arena.packing_blocks_routes(
                self.view,
                trial.group,
                trial.packed,
                trial.segments,
                trial.gaps,
                work,
            )? {
                return Ok(None);
            }
            trial
                .scoring
                .score(arena, trial.scored_nodes, work)
                .map(Some)
        })();
        transaction.rollback(arena);
        result
    }
}

fn retain_raw_children(
    arena: &GraphArena,
    root: Option<usize>,
    group: &[usize],
    out: &mut Vec<usize>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    for &node in group {
        step(work)?;
        if arena.ordered_graph.nodes[node].parent == root {
            out.push(node);
        }
    }
    Ok(())
}

#[derive(Default)]
struct PackingEdges {
    seen: HashSet<usize>,
    ordered: Vec<usize>,
}

struct Trial<'a> {
    group: &'a [usize],
    origin: Point,
    root: Option<usize>,
    scored_nodes: &'a [usize],
    scoring: &'a PackingFrame,
    packed: &'a [Vec<usize>],
    segments: &'a [[Point; 2]],
    gaps: [f64; 2],
    boxes: &'a [[Point; 2]],
    routed: bool,
}

struct CandidatePoints {
    points: Vec<Point>,
    seen: HashSet<[u64; 2]>,
}

impl CandidatePoints {
    fn new(origin: Point) -> Self {
        Self {
            points: vec![origin],
            seen: HashSet::from([point_key(origin)]),
        }
    }

    fn insert(&mut self, point: Point) {
        if self.seen.insert(point_key(point)) {
            self.points.push(point);
        }
    }
}

fn point_key(point: Point) -> [u64; 2] {
    [point.x, point.y].map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

#[derive(Default)]
pub(super) struct Positions {
    pub(super) points: HashMap<usize, Point>,
    pub(super) order: Vec<usize>,
}

impl Positions {
    pub(super) fn record(&mut self, arena: &GraphArena, node: usize) -> Result<(), Error> {
        if let std::collections::hash_map::Entry::Vacant(record) = self.points.entry(node) {
            record.insert(arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?);
            self.order.push(node);
        }
        Ok(())
    }

    pub(super) fn restore(
        &self,
        arena: &mut GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        for &node in &self.order {
            step(work)?;
            arena.node_state[node].top_left = Some(self.points[&node]);
        }
        Ok(())
    }
}

pub(super) fn offset(to: Point, from: Point) -> Point {
    Point {
        x: to.x - from.x,
        y: to.y - from.y,
    }
}

pub(super) fn translate(arena: &mut GraphArena, node: usize, delta: Point) -> Result<(), Error> {
    let point = arena.node_state[node]
        .top_left
        .as_mut()
        .ok_or(Error::InvalidGraph)?;
    point.x += delta.x;
    point.y += delta.y;
    Ok(())
}

fn translate_rows(
    arena: &mut GraphArena,
    nodes: &[usize],
    delta: Point,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    for &node in nodes {
        step(work)?;
        translate(arena, node, delta)?;
    }
    Ok(())
}
