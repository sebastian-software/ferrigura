// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/stages.go,
// internal/placementcost/graph.go and internal/layoutgraph/segment_crossing.go.

use std::cell::Cell;
use std::collections::HashMap;

use serde::Serialize;

use super::compaction::Axis;
use super::measured::MeasuredComponent;
use super::sized_cost::clusters::ClusterLink;
use super::sized_cost::{Bounds, EdgeCost, NodeScoreOptions, ScoringChecks};
use super::transition::{
    Spacing, edge_gaps, end, loop_reservations, overlaps_at, start, within_overlap_prefilter,
};
use super::{HerdFence, MAX_OPTIMIZATION_WORK, PlacementOrder, Work, geometry_order_ranks};
use crate::layout_graph::{
    Component, Direction, LayoutGraph, OrientationTrial, compound_child_fit_shift,
    compound_frame_inside, geometry::crossings::graph::graph_edge_crossings,
    tree_preprocess::TreePreprocess, wrap_compound_frame,
};
use crate::limits::{Cancellation, scoring::ScoringPoll};
use crate::placement::{PackFrame, PackScope, repack_compound_scope};
use crate::routing::LoopExtents;
use crate::{Error, Graph, MAX_EDGES, MAX_NODES, NodeGeometry, Point, valid_dimension};

mod axis;
mod clusters;
mod equidistance;
mod gap;
mod session;
mod swap;

#[cfg(test)]
mod tests;

const MAX_GRAPH_SIZE: f64 = 30_000.0;
const CROSSING_COST_WEIGHT: f64 = 0.110_592;
const ROUTING_PADDING: f64 = 1000.0;

#[derive(Clone, Copy)]
struct GraphScoreOptions {
    node: NodeScoreOptions,
    // An explicit Go abduction slice bypasses restored-child symmetry.
    restore_symmetry_children: bool,
}

impl From<NodeScoreOptions> for GraphScoreOptions {
    fn from(node: NodeScoreOptions) -> Self {
        Self {
            node,
            restore_symmetry_children: true,
        }
    }
}

#[derive(Clone, Copy)]
struct GraphScore {
    edge_length: f64,
    crossings: u32,
}

pub(crate) use clusters::{ClusterMember, ClusterRefinement};

#[derive(Debug, Serialize)]
pub struct RefinementSnapshot {
    pub(crate) stage: Stage,
    pub(crate) nodes: Vec<NodeGeometry>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Stage {
    SwapStuff,
    Transpose,
    AlignAxes,
    GapNormalization,
    PostGapAlignAxes,
    OptimizeClusters,
    PostClusterAlignAxes,
    BalanceSymmetry,
    Equidistance,
    FinalAlignAxes,
    BinPack,
    Rescale,
}

/// Runs rectangular alignment, symmetry, and equidistance, then adds routing
/// padding after global swap, transpose, and gap reduction. The order
/// indexes authored siblings into the prepared node order.
///
/// # Errors
/// Returns an error for invalid bodies or exhausted refinement work.
pub fn refine_flat_component(
    graph: &Graph,
    bodies: &[NodeGeometry],
    order: PlacementOrder<'_>,
) -> Result<Vec<NodeGeometry>, Error> {
    refine_flat_component_for_trial(graph, bodies, order, &mut OrientationTrial::default())
}

pub(crate) fn refine_flat_component_for_trial(
    graph: &Graph,
    bodies: &[NodeGeometry],
    order: PlacementOrder<'_>,
    orientation: &mut OrientationTrial,
) -> Result<Vec<NodeGeometry>, Error> {
    let mut nodes = refine_component(
        graph,
        bodies,
        order,
        RefinementTopology {
            orientation: Some(orientation),
            ..RefinementTopology::default()
        },
        |_, _| {},
    )?;
    crate::placement::repack_flat_components(graph, &mut nodes, order.obstacles)?;
    pad(&mut nodes);
    Ok(nodes)
}

/// Records each geometric refinement stage and the routing padding.
///
/// # Errors
/// Returns the same errors as the rectangular refinements.
pub fn refinement_snapshots(
    graph: &Graph,
    bodies: &[NodeGeometry],
    order: PlacementOrder<'_>,
) -> Result<Vec<RefinementSnapshot>, Error> {
    let mut snapshots = Vec::new();
    let mut nodes = refine_component(
        graph,
        bodies,
        order,
        RefinementTopology::default(),
        |stage, nodes| {
            snapshots.push(RefinementSnapshot {
                stage,
                nodes: nodes.to_vec(),
            });
        },
    )?;
    crate::placement::repack_flat_components(graph, &mut nodes, order.obstacles)?;
    snapshots.push(RefinementSnapshot {
        stage: Stage::BinPack,
        nodes: nodes.clone(),
    });
    pad(&mut nodes);
    snapshots.push(RefinementSnapshot {
        stage: Stage::Rescale,
        nodes,
    });
    Ok(snapshots)
}

#[derive(Default)]
pub(crate) struct RefinementTopology<'a> {
    pub tree_members: Option<&'a [bool]>,
    pub tree_sentinels: Option<&'a [bool]>,
    pub cluster_vessels: Option<&'a [bool]>,
    pub clusters: &'a [Option<ClusterLink>],
    pub incidence: Option<&'a [Vec<usize>]>,
    pub cluster_refinements: &'a mut [ClusterRefinement],
    pub orientation: Option<&'a mut OrientationTrial>,
}

pub(crate) fn refine_component(
    graph: &Graph,
    bodies: &[NodeGeometry],
    order: PlacementOrder<'_>,
    topology: RefinementTopology<'_>,
    mut observe: impl FnMut(Stage, &[NodeGeometry]),
) -> Result<Vec<NodeGeometry>, Error> {
    let separate_loop_corners = topology
        .orientation
        .as_ref()
        .is_some_and(|trial| trial.separate_loop_corners);
    let mut pass = Refinement::new_with_loop_corners(graph, bodies, order, separate_loop_corners)?;
    pass.tree_members = topology.tree_members;
    pass.tree_sentinels = topology.tree_sentinels;
    pass.cluster_vessels = topology.cluster_vessels;
    pass.scorer.set_clusters(topology.clusters);
    if let Some(incidence) = topology.incidence {
        pass.scorer.order_incidence(incidence)?;
        for (node, neighbors) in pass.adjacency.iter_mut().enumerate() {
            neighbors.clear();
            neighbors.extend(pass.scorer.neighbors(node));
        }
    }
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let mut untracked = OrientationTrial::default();
    pass.swap_stuff(
        graph,
        &mut work,
        topology.orientation.unwrap_or(&mut untracked),
        None,
    )?;
    observe(Stage::SwapStuff, &pass.nodes);
    pass.transpose_all(&mut work)?;
    observe(Stage::Transpose, &pass.nodes);
    pass.align(&mut work)?;
    observe(Stage::AlignAxes, &pass.nodes);
    let normalize_gaps_accepted = pass.normalize_gaps(&mut work)?;
    observe(Stage::GapNormalization, &pass.nodes);
    pass.refresh_turn_cost(graph)?;
    pass.scorer.set_clusters(topology.clusters);
    if let Some(incidence) = topology.incidence {
        pass.scorer.order_incidence(incidence)?;
    }
    if normalize_gaps_accepted {
        pass.align(&mut work)?;
    }
    observe(Stage::PostGapAlignAxes, &pass.nodes);

    if !topology.cluster_refinements.is_empty() {
        let mut links = topology.clusters.to_vec();
        let changed =
            pass.optimize_clusters(topology.cluster_refinements, &mut links, false, &mut work)?;
        observe(Stage::OptimizeClusters, &pass.nodes);
        if changed {
            pass.align(&mut work)?;
        }
        observe(Stage::PostClusterAlignAxes, &pass.nodes);
    }

    pass.balance_symmetry(&mut work)?;
    observe(Stage::BalanceSymmetry, &pass.nodes);
    let moved = pass.equidistance(&mut work)?;
    observe(Stage::Equidistance, &pass.nodes);
    if moved {
        pass.align(&mut work)?;
    }
    observe(Stage::FinalAlignAxes, &pass.nodes);
    if topology.tree_members.is_some() {
        crate::placement::repack_flat_components(graph, &mut pass.nodes, order.obstacles)?;
        observe(Stage::BinPack, &pass.nodes);
    }
    Ok(pass.nodes)
}

pub(crate) fn optimize_local_clusters(
    graph: &Graph,
    bodies: &mut [NodeGeometry],
    order: PlacementOrder<'_>,
    clusters: &mut [ClusterRefinement],
    links: &mut [Option<ClusterLink>],
) -> Result<(), Error> {
    let mut pass = Refinement::new(graph, bodies, order)?;
    pass.scorer.set_clusters(links);
    pass.optimize_clusters(clusters, links, true, &mut Work::new(MAX_OPTIMIZATION_WORK))?;
    bodies.clone_from_slice(&pass.nodes);
    Ok(())
}

fn pad(nodes: &mut [NodeGeometry]) {
    for node in nodes {
        node.x += ROUTING_PADDING;
        node.y += ROUTING_PADDING;
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompoundSwapCheckpoint {
    before: CompoundScores,
    after: CompoundScores,
    nodes: Vec<NodeGeometry>,
    stages: Vec<RefinementSnapshot>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompoundScores {
    cell_size: f64,
    turn: f64,
    crossing_cost: f64,
    crossings: u32,
    total: f64,
    terms: Vec<ScoreTerm>,
}

#[derive(Serialize)]
struct ScoreTerm {
    id: String,
    edge: f64,
    symmetry: f64,
}

pub(crate) struct CompoundProximity {
    pub nears: Vec<Vec<usize>>,
    pub herd_fences: Vec<Option<HerdFence>>,
}

#[derive(Default)]
pub(crate) struct CompoundGroups<'a> {
    pub vessels: &'a [bool],
    pub geometry: &'a mut [ClusterRefinement],
    pub links: &'a mut [Option<ClusterLink>],
}

pub(crate) fn refine_compound(
    input: &Graph,
    graph: &LayoutGraph,
    nodes: &[NodeGeometry],
    proximity: CompoundProximity,
    groups: CompoundGroups<'_>,
    trace: bool,
    orientation: &mut OrientationTrial,
) -> Result<(Vec<NodeGeometry>, Option<CompoundSwapCheckpoint>), Error> {
    let grouped = !groups.geometry.is_empty();
    let topology = if grouped {
        TreePreprocess::from_authored(graph)
    } else {
        graph.tree_preprocess()?
    };
    let authored: Vec<_> = (0..graph.nodes.len()).collect();
    let projected = MeasuredComponent::project_scope(
        input,
        graph,
        &Component {
            nodes: authored.clone(),
            edges: topology.edges.clone(),
        },
        &authored,
        graph.direction,
    );
    let mut pass = Refinement::new(&projected.graph, nodes, projected.order())?;
    pass.order = &topology.nodes;
    pass.compound = Some(Compound::new(
        graph,
        &topology,
        proximity.nears,
        proximity.herd_fences,
    ));
    pass.configure_compound_scorer()?;
    if grouped {
        pass.cluster_vessels = Some(groups.vessels);
        pass.scorer.set_clusters(groups.links);
        pass.scorer.order_incidence(&topology.incident)?;
        for (node, neighbors) in pass.adjacency.iter_mut().enumerate() {
            neighbors.clear();
            neighbors.extend(pass.scorer.neighbors(node));
        }
    }
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let before = trace.then(|| pass.score_snapshot(&mut work)).transpose()?;
    let mut cluster_swap = grouped
        .then(|| swap::ClusterSwap::new(groups.geometry, groups.links, &pass.nodes))
        .transpose()?;
    pass.swap_stuff(
        &projected.graph,
        &mut work,
        orientation,
        cluster_swap.as_mut(),
    )?;
    if let Some(cluster_swap) = cluster_swap {
        cluster_swap.update(groups.geometry, groups.links);
    }
    let swap = trace
        .then(|| -> Result<_, Error> { Ok((pass.score_snapshot(&mut work)?, pass.nodes.clone())) })
        .transpose()?;
    let mut stages = Vec::new();
    let mut observe = |stage, nodes: &[NodeGeometry]| {
        if trace {
            stages.push(RefinementSnapshot {
                stage,
                nodes: nodes.to_vec(),
            });
        }
    };
    pass.transpose_all(&mut work)?;
    observe(Stage::Transpose, &pass.nodes);
    pass.align(&mut work)?;
    observe(Stage::AlignAxes, &pass.nodes);
    let normalized = pass.normalize_gaps(&mut work)?;
    observe(Stage::GapNormalization, &pass.nodes);
    pass.refresh_turn_cost(&projected.graph)?;
    if grouped {
        pass.scorer.set_clusters(groups.links);
        pass.scorer.order_incidence(&topology.incident)?;
    }
    if normalized {
        pass.align(&mut work)?;
    }
    observe(Stage::PostGapAlignAxes, &pass.nodes);
    if grouped {
        let changed = pass.optimize_clusters(groups.geometry, groups.links, false, &mut work)?;
        observe(Stage::OptimizeClusters, &pass.nodes);
        if changed {
            pass.align(&mut work)?;
        }
        observe(Stage::PostClusterAlignAxes, &pass.nodes);
    }
    pass.balance_symmetry(&mut work)?;
    observe(Stage::BalanceSymmetry, &pass.nodes);
    let centered = pass.equidistance(&mut work)?;
    observe(Stage::Equidistance, &pass.nodes);
    if centered {
        pass.align(&mut work)?;
    }
    observe(Stage::FinalAlignAxes, &pass.nodes);
    pass.pack_compound(&projected.graph, &mut work)?;
    observe(Stage::BinPack, &pass.nodes);
    if !grouped {
        pad(&mut pass.nodes);
        observe(Stage::Rescale, &pass.nodes);
    }
    Ok((
        pass.nodes,
        before
            .zip(swap)
            .map(|(before, (after, nodes))| CompoundSwapCheckpoint {
                before,
                after,
                nodes,
                stages,
            }),
    ))
}

pub(super) struct Compound<'a> {
    graph: &'a LayoutGraph,
    topology: &'a TreePreprocess,
    ancestors: Vec<Vec<usize>>,
    nears: Vec<Vec<usize>>,
    herd_fences: Vec<Option<HerdFence>>,
    common_uncles: Vec<Vec<usize>>,
}

impl<'a> Compound<'a> {
    pub(super) fn new(
        graph: &'a LayoutGraph,
        topology: &'a TreePreprocess,
        nears: Vec<Vec<usize>>,
        herd_fences: Vec<Option<HerdFence>>,
    ) -> Self {
        let ancestors = graph
            .nodes
            .iter()
            .map(|node| {
                std::iter::successors(node.parent, |&index| graph.nodes[index].parent).collect()
            })
            .collect();
        Self {
            graph,
            topology,
            ancestors,
            nears,
            herd_fences,
            common_uncles: Vec::new(),
        }
    }

    pub(super) fn apply(&self, nodes: &mut [NodeGeometry]) {
        let mut frames: Vec<_> = self
            .topology
            .container_order()
            .into_iter()
            .filter_map(|index| index.checked_sub(1))
            .collect();
        frames.sort_by(|&a, &b| {
            (nodes[a].width * nodes[a].height)
                .total_cmp(&(nodes[b].width * nodes[b].height))
                .then(self.graph.nodes[a].id.cmp(&self.graph.nodes[b].id))
        });
        for index in frames {
            wrap_compound_frame(self.graph, index, nodes);
        }
    }

    pub(super) fn is_enclosing_pair(&self, a: usize, b: usize) -> bool {
        self.ancestors[a].contains(&b) || self.ancestors[b].contains(&a)
    }

    fn siblings(&self, node: usize) -> &[usize] {
        &self.topology.containers[self.graph.nodes[node].parent.map_or(0, |parent| parent + 1)]
    }

    pub(super) fn is_frame(&self, node: usize) -> bool {
        !self.graph.nodes[node].children.is_empty()
    }

    pub(super) fn parent(&self, node: usize) -> Option<usize> {
        self.graph.nodes[node].parent
    }

    pub(super) fn descends_from(&self, node: usize, parent: usize) -> bool {
        parent == node || self.ancestors[node].contains(&parent)
    }

    fn project_parent(&self, node: usize, parent: Option<usize>) -> Option<usize> {
        std::iter::once(node)
            .chain(self.ancestors[node].iter().copied())
            .find(|&other| self.parent(other) == parent)
    }

    fn shared_parent(&self, a: usize, b: usize) -> Option<usize> {
        self.ancestors[a]
            .iter()
            .copied()
            .find(|node| self.ancestors[b].contains(node))
    }

    fn branch(&self, node: usize, shared: Option<usize>) -> usize {
        let mut child = node;
        while self.graph.nodes[child].parent != shared {
            child = self.graph.nodes[child]
                .parent
                .expect("shared parent belongs to ancestry");
        }
        child
    }

    fn allows_container(&self, frame: usize, blocked: &[usize]) -> bool {
        !blocked.contains(&frame)
            && !self.graph.nodes[frame]
                .children
                .iter()
                .any(|child| blocked.contains(child))
    }

    fn has_leaky_edge(&self, node: usize, adjacency: &[Vec<usize>]) -> bool {
        self.ancestors.iter().enumerate().any(|(child, ancestors)| {
            ancestors.contains(&node)
                && adjacency[child]
                    .iter()
                    .any(|&other| other != node && !self.ancestors[other].contains(&node))
        })
    }
}

struct Refinement<'a> {
    nodes: Vec<NodeGeometry>,
    order: &'a [usize],
    ranks: Vec<usize>,
    edges: Vec<[usize; 2]>,
    adjacency: Vec<Vec<usize>>,
    gaps: Vec<Vec<Spacing>>,
    loops: Vec<LoopExtents>,
    scorer: EdgeCost,
    edge_length_cache: session::PlacementCostCache,
    non_center_port_cost: Cell<f64>,
    crossing_cost: f64,
    crossing_cost_used: Cell<bool>,
    compound: Option<Compound<'a>>,
    tree_members: Option<&'a [bool]>,
    tree_sentinels: Option<&'a [bool]>,
    cluster_vessels: Option<&'a [bool]>,
}

impl<'a> Refinement<'a> {
    fn new(
        graph: &Graph,
        bodies: &[NodeGeometry],
        order: PlacementOrder<'a>,
    ) -> Result<Self, Error> {
        Self::new_with_loop_corners(graph, bodies, order, false)
    }

    fn new_with_loop_corners(
        graph: &Graph,
        bodies: &[NodeGeometry],
        order: PlacementOrder<'a>,
        separate_loop_corners: bool,
    ) -> Result<Self, Error> {
        if graph.edges.len() > MAX_EDGES || graph.nodes.len() > MAX_NODES {
            return Err(Error::WorkLimit);
        }
        Self::from_bodies(
            graph,
            bodies,
            order,
            cell_size(bodies),
            separate_loop_corners,
        )
    }

    #[cfg(test)]
    fn for_positioned_graph(
        graph: &Graph,
        bodies: &[NodeGeometry],
        order: PlacementOrder<'a>,
        cell: f64,
    ) -> Result<Self, Error> {
        Self::from_bodies(graph, bodies, order, cell, false)
    }

    fn from_bodies(
        graph: &Graph,
        bodies: &[NodeGeometry],
        order: PlacementOrder<'a>,
        cell: f64,
        separate_loop_corners: bool,
    ) -> Result<Self, Error> {
        if graph.nodes.len() != bodies.len()
            || bodies.is_empty()
            || graph
                .nodes
                .iter()
                .zip(bodies)
                .any(|(node, body)| node.id != body.id || node.is_group || node.parent_id.is_some())
        {
            return Err(Error::UnsupportedGraph);
        }
        if bodies.iter().any(|node| {
            !node.x.is_finite()
                || !node.y.is_finite()
                || !valid_dimension(node.width)
                || !valid_dimension(node.height)
        }) {
            return Err(Error::InvalidGraph);
        }
        let indices: HashMap<_, _> = bodies
            .iter()
            .enumerate()
            .map(|(i, body)| (body.id.as_str(), i))
            .collect();
        if indices.len() != bodies.len() {
            return Err(Error::InvalidGraph);
        }
        let mut adjacency = vec![Vec::new(); bodies.len()];
        let mut edges = Vec::with_capacity(graph.edges.len());
        for edge in &graph.edges {
            let a = *indices
                .get(edge.source.as_str())
                .ok_or(Error::InvalidGraph)?;
            let b = *indices
                .get(edge.target.as_str())
                .ok_or(Error::InvalidGraph)?;
            adjacency[a].push(b);
            if a != b {
                adjacency[b].push(a);
            }
            edges.push([a, b]);
        }
        let loops = loop_reservations(graph, bodies, separate_loop_corners);
        let gaps = edge_gaps(graph, &loops)?;
        let mut scorer = EdgeCost::new(graph, bodies, cell, order.obstacles)?;
        scorer.restore_full_turn_cost();
        let edge_count = u32::try_from(edges.len()).map_err(|_| Error::WorkLimit)?;
        let crossing_cost = CROSSING_COST_WEIGHT * f64::from(edge_count) * scorer.max_edge_length();
        Ok(Self {
            nodes: bodies.to_vec(),
            order: order.obstacles,
            ranks: geometry_order_ranks(bodies.len(), order.entities)?,
            edge_length_cache: session::PlacementCostCache::new(bodies.len(), &edges),
            non_center_port_cost: Cell::new(0.0),
            edges,
            adjacency,
            gaps,
            loops,
            scorer,
            crossing_cost,
            crossing_cost_used: Cell::new(false),
            compound: None,
            tree_members: None,
            tree_sentinels: None,
            cluster_vessels: None,
        })
    }

    fn refresh_turn_cost(&mut self, graph: &Graph) -> Result<(), Error> {
        self.scorer = EdgeCost::new(graph, &self.nodes, cell_size(&self.nodes), self.order)?;
        self.scorer.restore_full_turn_cost();
        self.configure_compound_scorer()
    }

    fn configure_compound_scorer(&mut self) -> Result<(), Error> {
        if let Some(compound) = &self.compound {
            let graph = compound.graph;
            let ids: Vec<_> = graph.nodes.iter().map(|node| node.id).collect();
            let parents: Vec<_> = graph.nodes.iter().map(|node| node.parent).collect();
            let authored: Vec<_> = (0..ids.len()).collect();
            let directions = parents
                .iter()
                .map(|parent| {
                    compass(parent.map_or(graph.direction, |parent| graph.nodes[parent].direction))
                })
                .collect();
            self.scorer
                .set_positioned_compound(&ids, &parents, &authored, directions)?;
            self.scorer
                .set_global_proximity(compound.nears.clone(), compound.herd_fences.clone());
            self.scorer
                .set_common_uncles(compound.common_uncles.clone());
        }
        Ok(())
    }

    fn score_snapshot(&self, work: &mut Work) -> Result<CompoundScores, Error> {
        let terms = self
            .order
            .iter()
            .map(|&node| {
                Ok(ScoreTerm {
                    id: self.nodes[node].id.clone(),
                    edge: self.scorer.score(node, &self.nodes, work)?,
                    symmetry: self.scorer.symmetry(node, &self.nodes, work)?,
                })
            })
            .collect::<Result<_, Error>>()?;
        let score = self.graph_score(work, true)?;
        Ok(CompoundScores {
            cell_size: cell_size(&self.nodes),
            turn: self.scorer.turn_cost(),
            crossing_cost: self.crossing_cost,
            crossings: score.crossings,
            total: score.edge_length,
            terms,
        })
    }

    fn score(&self, work: &mut Work) -> Result<f64, Error> {
        self.score_with_direction(work, true)
    }

    fn score_with_direction(
        &self,
        work: &mut Work,
        penalize_direction: bool,
    ) -> Result<f64, Error> {
        self.score_with_cancellation(work, penalize_direction, Cancellation::None)
    }

    fn score_with_cancellation(
        &self,
        work: &mut Work,
        penalize_direction: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Error> {
        self.score_with_options(
            work,
            NodeScoreOptions::sized(penalize_direction),
            cancellation,
        )
    }

    fn score_with_options(
        &self,
        work: &mut Work,
        options: NodeScoreOptions,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Error> {
        if matches!(cancellation, Cancellation::None) {
            let workers = session::workers::available_workers(self.order.len());
            return self.score_with_worker_context(work, options, workers, || Cancellation::None);
        }
        self.memoized_graph_score(work, options, cancellation, |work, poll| {
            let check = || poll.check().map_err(|_| Error::Cancelled);
            let checks = ScoringChecks(Some(&check));
            let mut sum = 0.0;
            for &node in self.order {
                let value = self.scorer.graph_score_term_with_checks(
                    node,
                    &self.nodes,
                    work,
                    options.into(),
                    checks,
                    cancellation,
                )?;
                check()?;
                sum += value;
            }
            Ok(sum)
        })
    }

    fn score_with_worker_context<'context>(
        &self,
        work: &mut Work,
        options: impl Into<GraphScoreOptions>,
        workers: usize,
        context: impl Fn() -> Cancellation<'context> + Sync,
    ) -> Result<f64, Error> {
        let options = options.into();
        self.memoized_graph_score(work, options.node, context(), |work, _| {
            self.graph_score_sum_with_context(work, options, workers, context)
        })
    }

    fn memoized_graph_score(
        &self,
        work: &mut Work,
        options: NodeScoreOptions,
        cancellation: Cancellation<'_>,
        score_terms: impl FnOnce(&mut Work, &ScoringPoll<'_>) -> Result<f64, Error>,
    ) -> Result<f64, Error> {
        let poll = ScoringPoll::new(cancellation).map_err(|_| Error::Cancelled)?;
        let header = self.edge_length_options_header(options);
        let hash = self.edge_length_cache.key(header, &self.nodes);
        if let Some(cached) = self.edge_length_cache.get(hash) {
            work.add(session::from_units(cached.units)?)?;
            return Ok(cached.value);
        }
        let used = work.0.used();
        let sum = score_terms(work, &poll)?;
        let crossings = self.crossings_with_cancellation(work, cancellation)?;
        let value = self.finish_graph_score(sum, crossings).edge_length;
        // The source derives CrossingCost before its final checkpoint, even
        // when that last check rejects publication of the memoized score.
        self.crossing_cost_used.set(true);
        poll.check().map_err(|_| Error::Cancelled)?;
        self.edge_length_cache
            .store(hash, value, work.0.used() - used);
        Ok(value)
    }

    fn graph_score(&self, work: &mut Work, penalize_direction: bool) -> Result<GraphScore, Error> {
        self.graph_score_options(work, NodeScoreOptions::sized(penalize_direction))
    }

    fn graph_score_options(
        &self,
        work: &mut Work,
        options: NodeScoreOptions,
    ) -> Result<GraphScore, Error> {
        let workers = session::workers::available_workers(self.order.len());
        self.graph_score_with_workers(work, options, workers)
    }

    fn graph_score_with_workers(
        &self,
        work: &mut Work,
        options: NodeScoreOptions,
        workers: usize,
    ) -> Result<GraphScore, Error> {
        let total = self.graph_score_sum_with_workers(work, options, workers)?;
        let crossings = self.crossings(work)?;
        Ok(self.finish_graph_score(total, crossings))
    }

    fn graph_score_sum(&self, work: &mut Work, options: NodeScoreOptions) -> Result<f64, Error> {
        let workers = session::workers::available_workers(self.order.len());
        self.graph_score_sum_with_workers(work, options, workers)
    }

    fn graph_score_sum_with_workers(
        &self,
        work: &mut Work,
        options: NodeScoreOptions,
        workers: usize,
    ) -> Result<f64, Error> {
        self.graph_score_sum_with_context(work, options.into(), workers, || Cancellation::None)
    }

    fn graph_score_sum_with_context<'context>(
        &self,
        work: &mut Work,
        options: GraphScoreOptions,
        workers: usize,
        context: impl Fn() -> Cancellation<'context> + Sync,
    ) -> Result<f64, Error> {
        let scorer = &self.scorer;
        let nodes = &self.nodes;
        session::workers::sum_node_terms(
            self.order,
            self.edges.len(),
            workers,
            work,
            || {
                let cancellation = context();
                (cancellation, ScoringPoll::deferred(cancellation))
            },
            |(cancellation, poll), node, work| {
                let check = || poll.check().map_err(|_| Error::Cancelled);
                let checks = match cancellation {
                    Cancellation::None => ScoringChecks(None),
                    _ => ScoringChecks(Some(&check)),
                };
                let value = scorer.graph_score_term_with_checks(
                    node,
                    nodes,
                    work,
                    options,
                    checks,
                    *cancellation,
                )?;
                check()?;
                Ok(value)
            },
        )
    }

    fn graph_score_term(
        &self,
        node: usize,
        work: &mut Work,
        options: NodeScoreOptions,
    ) -> Result<f64, Error> {
        self.scorer.graph_score_term_with_checks(
            node,
            &self.nodes,
            work,
            options.into(),
            ScoringChecks(None),
            Cancellation::None,
        )
    }

    fn finish_graph_score(&self, sum: f64, crossings: u32) -> GraphScore {
        // Go arm64 uses a fused multiply/add for this term.
        let edge_length = if cfg!(target_arch = "aarch64") {
            self.crossing_cost.mul_add(f64::from(crossings), sum)
        } else {
            sum + self.crossing_cost * f64::from(crossings)
        };
        GraphScore {
            edge_length,
            crossings,
        }
    }

    fn charge_crossings(&self, work: &mut Work) -> Result<(), Error> {
        // Preserve the native refinement's aggregate pair budget while the
        // scorer skips pairs that cannot cross across container levels.
        let edges = self.edges.len();
        work.add(edges.saturating_mul(edges.saturating_sub(1)) / 2)
    }

    fn crossings(&self, work: &mut Work) -> Result<u32, Error> {
        self.crossings_with_cancellation(work, Cancellation::None)
    }

    fn crossings_with_cancellation(
        &self,
        work: &mut Work,
        cancellation: Cancellation<'_>,
    ) -> Result<u32, Error> {
        self.charge_crossings(work)?;
        let crossings = graph_edge_crossings(
            self.edges.iter().copied().map(Some),
            |node| Some((self.crossing_level(node), self.center(node))),
            cancellation,
        )
        .map_err(|_| Error::Cancelled)?;
        u32::try_from(crossings).map_err(|_| Error::WorkLimit)
    }

    fn crossing_level(&self, node: usize) -> usize {
        self.compound
            .as_ref()
            .map_or(0, |scope| scope.ancestors[node].len())
    }

    fn component(
        &self,
        start: usize,
        blocked: &[usize],
        work: &mut Work,
    ) -> Result<Vec<usize>, Error> {
        self.component_excluding(start, blocked, None, work)
    }

    fn component_excluding(
        &self,
        start: usize,
        blocked: &[usize],
        excluded: Option<&[bool]>,
        work: &mut Work,
    ) -> Result<Vec<usize>, Error> {
        let mut stack = vec![start];
        let mut seen = excluded.map_or_else(|| vec![false; self.nodes.len()], <[bool]>::to_vec);
        for &node in blocked {
            seen[node] = true;
        }
        let mut nodes = Vec::new();
        while let Some(node) = stack.pop() {
            work.add(1)?;
            if seen[node] {
                continue;
            }
            seen[node] = true;
            nodes.push(node);
            stack.extend(self.adjacency[node].iter().rev().copied());
        }
        Ok(nodes)
    }

    fn connected_nodes(
        &self,
        start: usize,
        blocked: &[usize],
        work: &mut Work,
    ) -> Result<Vec<usize>, Error> {
        let Some(compound) = &self.compound else {
            return self.component(start, blocked, work);
        };
        let mut queued = vec![start];
        let mut seen = vec![false; self.nodes.len()];
        seen[start] = true;
        let mut next = 0;
        let mut reached = Vec::new();
        while let Some(&node) = queued.get(next) {
            next += 1;
            work.add(1)?;
            if blocked.iter().any(|&other| {
                node == other
                    || compound.ancestors[node].contains(&other)
                    || compound.ancestors[other].contains(&node)
                        && !compound.ancestors[start].contains(&node)
                        && start != node
            }) {
                continue;
            }
            reached.push(node);
            let mut enqueue = |index: usize| {
                if !seen[index] {
                    seen[index] = true;
                    queued.push(index);
                }
            };
            for &other in &self.adjacency[node] {
                if !blocked.contains(&other) {
                    enqueue(other);
                }
            }
            if let Some(parent) = compound.graph.nodes[node].parent
                && compound.allows_container(parent, blocked)
            {
                enqueue(parent);
            }
            if compound.allows_container(node, blocked) {
                for &child in &compound.graph.nodes[node].children {
                    enqueue(child);
                }
            }
        }
        Ok(reached)
    }

    fn reachable_with_nears(
        &self,
        start: usize,
        blocked: &[usize],
        work: &mut Work,
    ) -> Result<Vec<usize>, Error> {
        let Some(compound) = &self.compound else {
            return self.component(start, blocked, work);
        };
        let mut queued = vec![start];
        let mut seen = vec![false; self.nodes.len()];
        seen[start] = true;
        for &other in blocked {
            seen[other] = true;
        }
        let parent = compound.graph.nodes[start].parent;
        let mut next = 0;
        while let Some(&node) = queued.get(next) {
            next += 1;
            work.add(1 + self.adjacency[node].len() + compound.nears[node].len())?;
            let neighbors = self.adjacency[node].iter().chain(
                compound.nears[node]
                    .iter()
                    .filter(|&&near| compound.graph.nodes[near].parent == parent),
            );
            for &other in neighbors {
                if !seen[other] {
                    seen[other] = true;
                    queued.push(other);
                }
            }
        }
        Ok(queued)
    }

    fn translate_subtrees(&mut self, moving: &[usize], delta: Point) {
        if self.compound.is_none() {
            self.translate(moving, delta);
            return;
        }
        for &index in moving {
            let position = Point {
                x: self.nodes[index].x + delta.x,
                y: self.nodes[index].y + delta.y,
            };
            self.move_subtree(index, position);
        }
    }

    fn transpose_reachable(
        &self,
        start: usize,
        blocked: &[usize],
        include_containers: bool,
        work: &mut Work,
    ) -> Result<Vec<usize>, Error> {
        if !include_containers || self.compound.is_none() {
            return self.component(start, blocked, work);
        }
        let compound = self.compound.as_ref().expect("compound reachability");
        let mut queue = vec![start];
        let mut seen = vec![false; self.nodes.len()];
        seen[start] = true;
        for &node in blocked {
            seen[node] = true;
        }
        let mut i = 0;
        while let Some(&node) = queue.get(i) {
            i += 1;
            work.add(self.nodes.len() + self.adjacency[node].len())?;
            let mut enqueue = |other: usize| {
                if !seen[other] {
                    queue.push(other);
                    seen[other] = true;
                }
            };
            for &other in &self.adjacency[node] {
                enqueue(other);
            }
            for &other in self.order {
                if compound.is_enclosing_pair(node, other) {
                    enqueue(other);
                }
            }
        }
        Ok(queue)
    }

    fn pack_compound(&mut self, graph: &Graph, work: &mut Work) -> Result<(), Error> {
        let compound = self.compound.as_ref().expect("compound packing");
        for container in compound.topology.container_order() {
            let frame = container.checked_sub(1);
            let children = &compound.topology.containers[container];
            let mut contained = vec![false; self.nodes.len()];
            let mut components = Vec::new();
            let inside = |node| {
                frame.is_none_or(|frame| node != frame && compound.descends_from(node, frame))
            };
            for &start in children {
                if contained[start] {
                    continue;
                }
                let reachable = self.pack_reachable(start, frame, true, work)?;
                let external = reachable.iter().copied().any(|node| {
                    self.adjacency[node]
                        .iter()
                        .any(|&peer| Some(peer) != frame && !inside(peer))
                        || compound.nears[node].iter().any(|&peer| {
                            compound.parent(node) != compound.parent(peer)
                                || Some(peer) != frame && !inside(peer)
                        })
                });
                if !external {
                    for &node in &reachable {
                        contained[node] = true;
                    }
                    components.push(reachable);
                }
            }
            if components.is_empty() {
                continue;
            }
            let mut added = contained.clone();
            let mut anchors = Vec::new();
            for &start in children {
                if added[start] {
                    continue;
                }
                let mut reachable = self.pack_reachable(start, frame, false, work)?;
                reachable.retain(|&node| !contained[node]);
                for &node in &reachable {
                    added[node] = true;
                }
                anchors.push(reachable);
            }
            if frame.is_none() && components.len() == 1 && anchors.is_empty() {
                continue;
            }
            if components.iter().chain(&anchors).flatten().any(|&node| {
                compound.graph.nodes[node]
                    .label
                    .as_ref()
                    .is_some_and(|label| {
                        label.width > self.nodes[node].width
                            || label.height > self.nodes[node].height
                    })
            }) {
                return Err(Error::UnsupportedGraph);
            }
            let before = self.nodes.clone();
            let surrounding = frame.map(|frame| {
                let body = &self.nodes[frame];
                PackFrame {
                    index: frame,
                    anchor: compound_frame_inside(compound.graph, frame, body),
                    score: Default::default(),
                    size: Point {
                        x: body.width.round(),
                        y: body.height.round(),
                    },
                }
            });
            let packed = repack_compound_scope(
                graph,
                &mut self.nodes,
                PackScope {
                    graph: compound.graph,
                    components: &components,
                    anchors: &anchors,
                    children,
                    ancestors: &compound.ancestors,
                    frame: surrounding,
                },
            )?;
            if packed && let Some(frame) = frame {
                wrap_compound_frame(compound.graph, frame, &mut self.nodes);
                if self.wrapped_frame_invalid(frame, children, work)? {
                    self.nodes = before;
                }
            }
        }
        Ok(())
    }

    fn pack_reachable(
        &self,
        start: usize,
        frame: Option<usize>,
        contained: bool,
        work: &mut Work,
    ) -> Result<Vec<usize>, Error> {
        let compound = self.compound.as_ref().expect("compound packing");
        let mut queue = vec![start];
        let mut seen = vec![false; self.nodes.len()];
        seen[start] = true;
        let mut next = 0;
        while let Some(&node) = queue.get(next) {
            next += 1;
            work.add(
                1 + self.adjacency[node].len() + compound.nears[node].len() + self.nodes.len(),
            )?;
            let mut enqueue = |index: usize| {
                let eligible = frame.is_none_or(|frame| {
                    index != frame && (!contained || compound.descends_from(index, frame))
                });
                if eligible && !seen[index] {
                    seen[index] = true;
                    queue.push(index);
                }
            };
            for &peer in &self.adjacency[node] {
                enqueue(peer);
            }
            if contained {
                for &peer in &compound.nears[node] {
                    if compound.parent(peer) == frame {
                        enqueue(peer);
                    }
                }
            }
            for &peer in self.order {
                if compound.is_enclosing_pair(node, peer) {
                    enqueue(peer);
                }
            }
        }
        Ok(queue)
    }

    fn wrapped_frame_invalid(
        &self,
        frame: usize,
        children: &[usize],
        work: &mut Work,
    ) -> Result<bool, Error> {
        let compound = self.compound.as_ref().expect("compound packing");
        let body = &self.nodes[frame];
        let covers = |a: &NodeGeometry, b: &NodeGeometry| {
            a.x <= b.x
                && a.y <= b.y
                && a.x + a.width >= b.x + b.width
                && a.y + a.height >= b.y + b.height
        };
        if compound
            .parent(frame)
            .is_some_and(|parent| !covers(&self.nodes[parent], body))
            || children
                .iter()
                .any(|&child| !covers(body, &self.nodes[child]))
        {
            return Ok(true);
        }
        for (index, other) in self.nodes.iter().enumerate() {
            work.add(1)?;
            if index != frame
                && !compound.is_enclosing_pair(frame, index)
                && overlaps_at(
                    body,
                    other,
                    Point {
                        x: body.x,
                        y: body.y,
                    },
                    self.gaps[frame][index],
                )
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn mirror_frame_children(&mut self) {
        if let Some(compound) = &self.compound {
            for frame in compound
                .topology
                .container_order()
                .into_iter()
                .filter_map(|index| index.checked_sub(1))
            {
                let delta = compound_child_fit_shift(compound.graph, frame, &self.nodes);
                for (node, ancestors) in self.nodes.iter_mut().zip(&compound.ancestors) {
                    if ancestors.contains(&frame) {
                        node.x += delta.x;
                        node.y += delta.y;
                    }
                }
            }
        }
    }

    fn is_tree_member(&self, node: usize) -> bool {
        self.tree_members.is_some_and(|members| members[node])
    }

    fn is_tree_sentinel(&self, node: usize) -> bool {
        self.tree_sentinels.is_some_and(|sentinels| sentinels[node])
    }

    fn is_cluster_vessel(&self, node: usize) -> bool {
        self.cluster_vessels.is_some_and(|vessels| vessels[node])
    }

    fn center(&self, index: usize) -> Point {
        Bounds::from(&self.nodes[index]).center()
    }

    fn orientation(&self, a: usize, b: usize) -> Option<i32> {
        Bounds::from(&self.nodes[a]).direction_relative_to(Bounds::from(&self.nodes[b]))
    }

    fn translate(&mut self, moving: &[usize], delta: Point) {
        for &index in moving {
            self.nodes[index].x += delta.x;
            self.nodes[index].y += delta.y;
        }
    }

    fn move_subtree(&mut self, index: usize, position: Point) {
        let delta = Point {
            x: position.x - self.nodes[index].x,
            y: position.y - self.nodes[index].y,
        };
        if let Some(compound) = &self.compound {
            for (child, ancestors) in compound.ancestors.iter().enumerate() {
                if ancestors.contains(&index) {
                    self.nodes[child].x += delta.x;
                    self.nodes[child].y += delta.y;
                }
            }
        }
        self.nodes[index].x = position.x;
        self.nodes[index].y = position.y;
    }

    fn wrap_containers(&mut self) {
        if let Some(compound) = &self.compound {
            compound.apply(&mut self.nodes);
        }
    }

    fn validate_move(
        &self,
        before: &[NodeGeometry],
        moving: &[usize],
        work: &mut Work,
    ) -> Result<bool, Error> {
        let mut changed = Vec::new();
        let moving = if self.compound.is_some() {
            changed.extend(
                self.nodes
                    .iter()
                    .zip(before)
                    .enumerate()
                    .filter_map(|(i, (a, b))| (a != b).then_some(i)),
            );
            changed.as_slice()
        } else {
            moving
        };
        for &a in moving {
            for b in 0..self.nodes.len() {
                work.add(1)?;
                if a == b
                    || self
                        .compound
                        .as_ref()
                        .is_some_and(|compound| compound.is_enclosing_pair(a, b))
                {
                    continue;
                }
                let previous = &before[a];
                let old = &before[b];
                let current = &self.nodes[a];
                let other = &self.nodes[b];
                let spacing = self.gaps[a][b];
                let point = Point {
                    x: current.x,
                    y: current.y,
                };
                if !within_overlap_prefilter(current, point, other)
                    || !overlaps_at(current, other, point, spacing)
                {
                    continue;
                }
                if !overlaps_at(
                    previous,
                    old,
                    Point {
                        x: previous.x,
                        y: previous.y,
                    },
                    spacing,
                ) {
                    return Ok(false);
                }
                if exact_overlap(current, other) && !exact_overlap(previous, old) {
                    return Ok(false);
                }
            }
        }
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let min = self
                .nodes
                .iter()
                .map(|node| start(axis, node))
                .fold(f64::INFINITY, f64::min)
                .round();
            let max = self
                .nodes
                .iter()
                .map(|node| end(axis, node))
                .fold(f64::NEG_INFINITY, f64::max)
                .round();
            if max - min > MAX_GRAPH_SIZE {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl EdgeCost {
    fn graph_score_term_with_checks(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut Work,
        options: GraphScoreOptions,
        checks: ScoringChecks<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Error> {
        let node_poll = ScoringPoll::deferred(cancellation);
        let first = Cell::new(true);
        let check_node = || {
            if first.replace(false) {
                node_poll.entry()
            } else {
                node_poll.check()
            }
            .map_err(|_| Error::Cancelled)
        };
        let node_checks = match cancellation {
            Cancellation::None => ScoringChecks(None),
            _ => ScoringChecks(Some(&check_node)),
        };
        let edge = self.score_with_checks(node, nodes, work, options.node, node_checks)?;
        if !options.node.include_sizes {
            return Ok(edge);
        }
        if !matches!(cancellation, Cancellation::None) {
            // ColumnCrossingCost has a preflight even for ordinary non-tables.
            ScoringPoll::new(cancellation).map_err(|_| Error::Cancelled)?;
        }
        let symmetry = self.symmetry_for_graph_score(
            node,
            nodes,
            work,
            checks,
            options.restore_symmetry_children,
        )?;
        Ok(self.edge_length_term(node, edge, symmetry))
    }
}

fn compass(direction: Option<Direction>) -> Option<i32> {
    direction.map(|direction| match direction {
        Direction::Top => 0,
        Direction::Right => 2,
        Direction::Bottom => 4,
        Direction::Left => -2,
    })
}

pub(super) fn cell_size(nodes: &[NodeGeometry]) -> f64 {
    let mut shortest = f64::INFINITY;
    let mut longest = f64::NEG_INFINITY;
    for n in nodes {
        shortest = shortest.min(n.width).min(n.height);
        longest = longest.max(n.width).max(n.height);
    }
    let cell = if longest < 3.0 * shortest {
        longest
    } else {
        3.0 * shortest / 2.0
    };
    cell.ceil().max(10.0)
}

pub(super) fn exact_overlap(a: &NodeGeometry, b: &NodeGeometry) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}
