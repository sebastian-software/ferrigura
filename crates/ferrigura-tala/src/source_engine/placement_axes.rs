// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, placement_axes.go, direction_agreement.go and layout.go.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{SourceStartup, container_direct::OrientationTrial, pipeline::MAX_GRAPH_SIZE};
use crate::Error;
use crate::layout_graph::{
    MAX_EDGES,
    geometry::go_max,
    source_views::{GraphArena, ViewId},
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::node_shape::D2ShapeKind;
use crate::quality::EVALUATION_LIMIT;
use crate::routing::SIDE_EDGE_SPACING;

mod directions;
mod ports;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

pub(super) struct PlacementAxesTrial {
    pub(super) seed: i64,
    pub(super) orientation: OrientationTrial,
    pub(super) port_lengths: HashMap<i64, f64>,
}

/// Attempts one alternate pipeline for the already selected seed.
pub(super) fn consider<T>(
    incumbent: &SourceStartup,
    incumbent_area: f64,
    cancellation: Cancellation<'_>,
    build_evaluated: impl FnOnce(PlacementAxesTrial) -> Result<(SourceStartup, T, f64), Error>,
) -> Result<Option<(SourceStartup, T)>, Error> {
    let eligibility = incumbent.orientation.unwrap_or_default();
    let prior = &incumbent.arena;
    let ports = PortDemand::measure(prior, prior.root(), cancellation)?;
    let distinct =
        eligibility.direction_eligible && !eligibility.source_eligible && ports.lengths.is_empty();
    if !eligibility.source_eligible && ports.lengths.is_empty() && !distinct {
        return Ok(None);
    }
    let before_flow = if distinct {
        Some(directions::measure(prior, prior.root(), cancellation)?)
    } else {
        None
    };
    let PortDemand {
        lengths,
        gaps,
        affected,
    } = ports;
    refine(cancellation, || {
        let trial = PlacementAxesTrial {
            seed: incumbent.seed,
            orientation: OrientationTrial {
                turn_sources: eligibility.source_eligible,
                distinct_directions: distinct,
                ..OrientationTrial::default()
            },
            port_lengths: lengths,
        };
        let (candidate, score, candidate_area) = build_evaluated(trial)?;
        if eligibility.source_eligible
            && (!candidate.orientation.unwrap_or_default().source_eligible
                || candidate_area > incumbent_area)
        {
            return Ok(None);
        }
        let graph = &candidate.arena;
        let root = graph.root();
        if let Some(before) = before_flow {
            let after = directions::measure(graph, root, cancellation)?;
            if after.distinct <= before.distinct
                || after.all < before.all
                || candidate_area > incumbent_area
            {
                return Ok(None);
            }
        }
        if !affected.is_empty() {
            let mut work = clearance_guard(cancellation)?;
            for &node in &graph.view(root).nodes {
                check(cancellation)?;
                let id = graph.ordered_graph.nodes[node].id;
                let Some(&previous) = affected.get(&id) else {
                    continue;
                };
                if !ports::preserves_clearance(prior, previous, graph, node, &mut work)? {
                    return Ok(None);
                }
                if let Some(&gap) = gaps.get(&id)
                    && ports::parallel_gap(graph, node, false).is_none_or(|after| after <= gap)
                {
                    return Ok(None);
                }
            }
        }
        let before =
            prior.source_inspect(prior.root(), cancellation, EVALUATION_LIMIT as i64, |_| {})?;
        let after = graph.source_inspect(root, cancellation, EVALUATION_LIMIT as i64, |_| {})?;
        if after.node_overlaps > before.node_overlaps
            || after.text_occlusions > before.text_occlusions
            || after.route_obstructions > before.route_obstructions
            || after.interior_crossings > before.interior_crossings
            || after.crossings > before.crossings
        {
            return Ok(None);
        }
        Ok(Some((candidate, score)))
    })
}

fn refine<T>(
    cancellation: Cancellation<'_>,
    build: impl FnOnce() -> Result<Option<T>, Error>,
) -> Result<Option<T>, Error> {
    let result = catch_unwind(AssertUnwindSafe(build));
    check(cancellation)?;
    match result {
        Ok(Ok(candidate)) => Ok(candidate),
        Ok(Err(Error::Cancelled)) => Err(Error::Cancelled),
        Ok(Err(_)) | Err(_) => Ok(None),
    }
}

pub(super) fn reserve_port_lengths(arena: &mut GraphArena, lengths: &HashMap<i64, f64>) {
    if lengths.is_empty() {
        return;
    }
    let view = arena.root();
    for index in 0..arena.view(view).nodes.len() {
        let slot = arena.view(view).nodes[index];
        let node = &mut arena.ordered_graph.nodes[slot];
        let Some(&length) = lengths.get(&node.id) else {
            continue;
        };
        match (node.desired_width, node.desired_height) {
            (None, Some(_)) => node.width = go_max(node.width, length),
            (Some(_), None) => node.height = go_max(node.height, length),
            _ => {}
        }
    }
}

#[derive(Default)]
struct PortDemand {
    lengths: HashMap<i64, f64>,
    gaps: HashMap<i64, f64>,
    affected: HashMap<i64, usize>,
}

impl PortDemand {
    fn measure(
        arena: &GraphArena,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let mut demand = Self::default();
        for &slot in &arena.view(view).nodes {
            check(cancellation)?;
            let state = &arena.node_state[slot];
            let node = &arena.ordered_graph.nodes[slot];
            let free = match (node.desired_width, node.desired_height) {
                (None, Some(_)) => node.width,
                (Some(_), None) => node.height,
                _ => continue,
            };
            let shape = arena.source_shape_kind(slot);
            if node.incident_edges.len() < 2
                || node.fixed_top_left.is_some()
                || !shape.is_rectangular()
                || shape.aspect_ratio_one()
                || state.is_container
                || matches!(
                    shape,
                    D2ShapeKind::Table | D2ShapeKind::Class | D2ShapeKind::Image
                )
                || state.invisible
            {
                continue;
            }
            let length = ((node.incident_edges.len() + 1) as f64) * SIDE_EDGE_SPACING;
            if length <= free || length > MAX_GRAPH_SIZE {
                continue;
            }
            if let Some(gap) = ports::parallel_gap(arena, slot, true)
                && gap < SIDE_EDGE_SPACING
            {
                let peer = ports::adjacent(arena, slot, node.incident_edges[0]);
                demand.lengths.insert(node.id, length);
                demand.gaps.insert(node.id, gap);
                demand.affected.insert(node.id, slot);
                demand
                    .affected
                    .insert(arena.ordered_graph.nodes[peer].id, peer);
            }
        }
        Ok(demand)
    }
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}

fn clearance_guard(cancellation: Cancellation<'_>) -> Result<WorkGuard<'_>, Error> {
    WorkGuard::new(cancellation, "PortClearance", MAX_EDGES as i64)
        .map_err(WorkError::into_layout_error)
}
