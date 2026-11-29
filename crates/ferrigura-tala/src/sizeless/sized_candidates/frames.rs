// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placement/{optimization_guard,sized_optimizer}.go.

use serde::{Deserialize, Serialize};

use crate::go_rand::GoRand;
use crate::layout_graph::HerdSide;
use crate::sizeless::HerdFence;
use crate::{Error, Graph, NodeGeometry, Point};

use super::super::{ClusterLink, FrameDescendant};
use super::{
    MAX_OPTIMIZATION_WORK, PlacementOrder, SizedCandidates, SizedEdgeCosts, SizedOptimizer, Work,
    perturb_sized_coordinate, round_sized_coordinate,
};

/// A descendant body measured relative to its enclosing placement frame.
#[derive(Clone, Copy, Deserialize)]
pub struct RelativeBody {
    pub id: i64,
    pub position: Point,
    pub width: f64,
    pub height: f64,
}

impl RelativeBody {
    // The full pipeline bounds the graph extent after placement. A fitted
    // descendant can already exceed the measurement limit when layout repeats.
    pub(crate) fn has_valid_geometry(self) -> bool {
        self.position.x.is_finite()
            && self.position.y.is_finite()
            && self.width.is_finite()
            && self.width >= 0.0
            && self.height.is_finite()
            && self.height >= 0.0
    }
}

/// Authored endpoints temporarily rebound to frame indices for local placement.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameAbduction {
    pub from: usize,
    pub to: usize,
    pub original_from: Option<RelativeBody>,
    pub original_to: Option<RelativeBody>,
}

/// Captures the initial sized search of a frame containing rebound connections.
/// # Errors
/// Rejects malformed frame ownership and unsupported placement geometry.
pub fn first_sized_candidates_with_frames(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    nears: &[Vec<usize>],
    herds: &[Option<HerdSide>],
    frame_ids: &[i64],
    abductions: &[FrameAbduction],
) -> Result<SizedCandidates, Error> {
    let mut optimizer =
        optimizer_with_frames(graph, seed, order, nears, herds, frame_ids, abductions)?;
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let node = optimizer.first_node(&mut work)?;
    optimizer.candidates(node, optimizer.state.phase.temperature, &mut work)
}

fn optimizer_with_frames(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    nears: &[Vec<usize>],
    herds: &[Option<HerdSide>],
    frame_ids: &[i64],
    abductions: &[FrameAbduction],
) -> Result<SizedOptimizer, Error> {
    let mut optimizer = SizedOptimizer::new_with_proximity(graph, seed, order, nears, herds)?;
    set_frame_metadata(&mut optimizer, frame_ids, abductions)?;
    Ok(optimizer)
}

pub(super) fn set_frame_metadata(
    optimizer: &mut SizedOptimizer,
    frame_ids: &[i64],
    abductions: &[FrameAbduction],
) -> Result<(), Error> {
    if frame_ids.len() != optimizer.state.nodes.len()
        || abductions.iter().any(|edge| {
            edge.from >= frame_ids.len()
                || edge.to >= frame_ids.len()
                || [edge.original_from, edge.original_to]
                    .into_iter()
                    .flatten()
                    .any(|body| !body.has_valid_geometry())
        })
    {
        return Err(Error::InvalidGraph);
    }
    optimizer.abductions = abductions.to_vec();
    optimizer.frame_ids = frame_ids.to_vec();
    Ok(())
}

pub struct FrameScoring<'a> {
    pub ids: &'a [i64],
    pub abductions: &'a [FrameAbduction],
    pub descendants: &'a [FrameDescendant],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameScoreSample {
    node: String,
    turn_cost: f64,
    edge_costs: Vec<Option<f64>>,
    symmetry: Vec<Option<f64>>,
}

/// Replays the edge-length objective at the initial sized frame search.
/// # Errors
/// Rejects malformed placement bindings and unsupported optimizer input.
pub fn first_sized_frame_edge_costs(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    nears: &[Vec<usize>],
    herds: &[Option<HerdSide>],
    frames: FrameScoring<'_>,
) -> Result<FrameScoreSample, Error> {
    let mut optimizer = optimizer_with_frames(
        graph,
        seed,
        order,
        nears,
        herds,
        frames.ids,
        frames.abductions,
    )?;
    optimizer
        .scorer
        .set_frames(frames.ids, frames.descendants, frames.abductions)?;
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let node = optimizer.first_node(&mut work)?;
    let candidates = optimizer.candidates(node, optimizer.state.phase.temperature, &mut work)?;
    let mut costs = SizedEdgeCosts {
        node: candidates.node,
        turn_cost: optimizer.scorer.turn_cost(),
        edge_costs: Vec::with_capacity(candidates.points.len()),
        symmetry: Vec::with_capacity(candidates.points.len()),
    };
    optimizer.choose_move(node, &candidates.points, false, &mut work, Some(&mut costs))?;
    Ok(FrameScoreSample {
        node: costs.node,
        turn_cost: costs.turn_cost,
        edge_costs: costs.edge_costs,
        symmetry: costs.symmetry,
    })
}

/// Runs the sized optimizer over projected enclosing frames and their children.
/// # Errors
/// Rejects malformed bindings, unsupported geometry, or exhausted work.
pub fn optimize_sized_frames(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    nears: &[Vec<usize>],
    herds: &[Option<HerdSide>],
    frames: FrameScoring<'_>,
    first_pass_only: bool,
) -> Result<Vec<NodeGeometry>, Error> {
    let mut optimizer = optimizer_with_frames(
        graph,
        seed,
        order,
        nears,
        herds,
        frames.ids,
        frames.abductions,
    )?;
    optimizer
        .scorer
        .set_frames(frames.ids, frames.descendants, frames.abductions)?;
    if first_pass_only {
        optimizer.pass(optimizer.state.phase.temperature)?;
        return Ok(optimizer.state.nodes);
    }
    super::compaction::run_sized_optimizer(&mut optimizer, graph.edges.len(), false, |_, _, _| {})?;
    Ok(optimizer.state.nodes)
}

pub(crate) struct ScopedBodies {
    pub nodes: Vec<NodeGeometry>,
    pub fences: Vec<Option<HerdFence>>,
}

pub(crate) struct ScopedCosts<'a> {
    pub frames: Option<FrameScoring<'a>>,
    pub common_uncles: Vec<Vec<usize>>,
    pub clusters: &'a [Option<ClusterLink>],
    pub scoped_container: bool,
}

pub(crate) fn optimize_scoped_bodies(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    nears: &[Vec<usize>],
    herds: &[Option<HerdSide>],
    costs: ScopedCosts<'_>,
) -> Result<ScopedBodies, Error> {
    let mut optimizer = SizedOptimizer::new_with_scope_proximity(
        graph,
        seed,
        order,
        nears,
        herds,
        costs.common_uncles,
        costs.clusters,
    )?;
    optimizer.scorer.set_clusters(costs.clusters);
    optimizer
        .scorer
        .set_scoped_container(costs.scoped_container);
    if let Some(frames) = costs.frames {
        set_frame_metadata(&mut optimizer, frames.ids, frames.abductions)?;
        optimizer
            .scorer
            .set_frames(frames.ids, frames.descendants, frames.abductions)?;
    }
    super::compaction::run_sized_optimizer(&mut optimizer, graph.edges.len(), false, |_, _, _| {})?;
    let fences = (0..optimizer.state.nodes.len())
        .map(|node| optimizer.scorer.herd_fence(node))
        .collect();
    Ok(ScopedBodies {
        nodes: optimizer.state.nodes,
        fences,
    })
}

#[derive(Clone, Copy)]
struct PositionedBody {
    id: i64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl PositionedBody {
    fn resolve(frame: &NodeGeometry, frame_id: i64, body: Option<RelativeBody>) -> Self {
        match body {
            Some(body) => Self {
                id: body.id,
                x: frame.x + body.position.x,
                y: frame.y + body.position.y,
                width: body.width,
                height: body.height,
            },
            None => Self {
                id: frame_id,
                x: frame.x,
                y: frame.y,
                width: frame.width,
                height: frame.height,
            },
        }
    }
}

pub(super) struct FrameMedian {
    neighbors: Vec<PositionedBody>,
    protruding: Vec<PositionedBody>,
}

impl FrameMedian {
    pub(super) fn new(optimizer: &SizedOptimizer, node: usize, neighbors: &[usize]) -> Self {
        let mut used = vec![false; optimizer.abductions.len()];
        let state = &optimizer.state;
        let neighbors = neighbors
            .iter()
            .map(|&other| {
                let mut replacement = None;
                for (used, edge) in used.iter_mut().zip(&optimizer.abductions) {
                    if *used {
                        continue;
                    }
                    if (edge.from, edge.to) == (node, other) && edge.original_to.is_some() {
                        replacement = edge.original_to;
                    } else if (edge.from, edge.to) == (other, node) && edge.original_from.is_some()
                    {
                        replacement = edge.original_from;
                    }
                    if replacement.is_some() {
                        *used = true;
                        break;
                    }
                }
                PositionedBody::resolve(
                    &state.nodes[other],
                    optimizer.frame_ids[other],
                    replacement,
                )
            })
            .collect();
        let mut protruding = Vec::new();
        for edge in &optimizer.abductions {
            let endpoints: [(usize, Option<RelativeBody>); 2] =
                [(edge.from, edge.original_from), (edge.to, edge.original_to)];
            for (owner, body) in endpoints {
                if let Some(body) = body
                    && owner == node
                {
                    protruding.push(PositionedBody::resolve(
                        &state.nodes[node],
                        optimizer.frame_ids[node],
                        Some(body),
                    ));
                }
            }
        }
        Self {
            neighbors,
            protruding,
        }
    }

    pub(super) fn minimizing_self(&self) -> bool {
        self.protruding.is_empty()
    }

    pub(super) fn jittered(
        &mut self,
        body: &NodeGeometry,
        cell: f64,
        temperature: f64,
        rng: &mut GoRand,
        origin: Option<Point>,
    ) -> Point {
        let mut median = center_median(&mut self.neighbors, cell);
        let x_floor = origin.map(|point| point.x / cell);
        let y_floor = origin.map(|point| point.y / cell);
        median.x = perturb_sized_coordinate(median.x, body.width / cell, temperature, x_floor, rng);
        median.y =
            perturb_sized_coordinate(median.y, body.height / cell, temperature, y_floor, rng);
        if !self.minimizing_self() {
            let interior = center_median(&mut self.protruding, cell);
            median.x -= interior.x - body.x / cell;
            median.y -= interior.y - body.y / cell;
        }
        Point {
            x: round_sized_coordinate(median.x, x_floor, cell),
            y: round_sized_coordinate(median.y, y_floor, cell),
        }
    }
}

fn center_median(bodies: &mut [PositionedBody], cell: f64) -> Point {
    let axis = |bodies: &mut [PositionedBody], coordinate: fn(&PositionedBody) -> (f64, f64)| {
        bodies.sort_unstable_by(|a, b| {
            let (a_start, a_extent) = coordinate(a);
            let (b_start, b_extent) = coordinate(b);
            (a_start + a_extent / 2.0)
                .total_cmp(&(b_start + b_extent / 2.0))
                .then(a.id.cmp(&b.id))
        });
        let middle = bodies.len() / 2;
        let (start, extent) = coordinate(&bodies[middle]);
        let mut center = start + extent / 2.0;
        if bodies.len().is_multiple_of(2) {
            let (start, extent) = coordinate(&bodies[middle - 1]);
            center = (center + start + extent / 2.0) / 2.0;
        }
        center / cell
    };
    Point {
        x: axis(bodies, |body| (body.x, body.width)),
        y: axis(bodies, |body| (body.y, body.height)),
    }
}
