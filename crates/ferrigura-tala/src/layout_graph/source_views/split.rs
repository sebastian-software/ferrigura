// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node,subgraph_access}.go.

use std::collections::{HashMap, HashSet};

use super::route_stage::SourceRouteGuard;
use super::{GraphArena, GraphEntities, GraphView, ViewId};
use crate::layout_graph::MAX_NODES;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

const STAGE: &str = "SplitSubgraphs";

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SplitOptions {
    pub(crate) include_containers: bool,
    pub(crate) include_nears: bool,
    pub(crate) traverse_trees: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SplitError {
    Work(WorkError),
    Route(crate::Error),
    NodeOwnershipLimit,
    MissingOwner,
    MissingTreeSentinel,
    Preflight(super::preflight::PreflightError),
}

impl SplitError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::Route(error) => error,
            Self::Preflight(error) => error.into_layout_error(),
            Self::NodeOwnershipLimit => crate::Error::WorkLimit,
            Self::MissingOwner | Self::MissingTreeSentinel => crate::Error::InvalidGraph,
        }
    }
}

impl From<WorkError> for SplitError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

pub(crate) trait SplitWork {
    fn step(&mut self) -> Result<(), SplitError>;
    fn finish(&self) -> Result<(), SplitError>;
}

impl SplitWork for WorkGuard<'_> {
    fn step(&mut self) -> Result<(), SplitError> {
        Ok(self.step()?)
    }

    fn finish(&self) -> Result<(), SplitError> {
        Ok(self.finish()?)
    }
}

impl SplitWork for SourceRouteGuard<'_> {
    fn step(&mut self) -> Result<(), SplitError> {
        self.step().map_err(SplitError::Route)
    }

    fn finish(&self) -> Result<(), SplitError> {
        self.finish().map_err(SplitError::Route)
    }
}

/// Prior Graph references for the source's active nodes and any extra nodes
/// reached during the split. Restoring ownership leaves the views alive.
#[derive(Debug)]
pub(crate) struct NodeGraphOwnershipJournal(HashMap<usize, Option<ViewId>>);

impl NodeGraphOwnershipJournal {
    pub(crate) fn original_graph(&self, node: usize) -> Option<Option<ViewId>> {
        self.0.get(&node).copied()
    }

    pub(crate) fn restore(&self, arena: &mut GraphArena) {
        for (&node, &graph) in &self.0 {
            arena.node_state[node].graph = graph;
        }
    }
}

impl GraphArena {
    /// The same ordered walk used by SplitSubgraphs, against live ownership.
    pub(crate) fn placement_reachable(
        &self,
        view: ViewId,
        start: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, SplitError> {
        Split {
            arena: self,
            source: view,
            views: Vec::new(),
            owners: HashMap::new(),
            journal: NodeGraphOwnershipJournal(HashMap::new()),
        }
        .reachable(
            start,
            SplitOptions {
                include_containers: false,
                include_nears: true,
                traverse_trees: true,
            },
            &[],
            work,
        )
    }

    pub(super) fn source_reachable(
        &self,
        start: usize,
        options: SplitOptions,
        ignore: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, SplitError> {
        self.source_reachable_filtered(start, options, ignore, None, work)
    }

    pub(super) fn source_reachable_filtered<'c>(
        &self,
        start: usize,
        options: SplitOptions,
        ignore: &[usize],
        allows: Option<&mut ReachabilityFilter<'_, WorkGuard<'c>>>,
        work: &mut WorkGuard<'c>,
    ) -> Result<Vec<usize>, SplitError> {
        let source = self.node_state[start]
            .graph
            .ok_or(SplitError::MissingOwner)?;
        Split {
            arena: self,
            source,
            views: Vec::new(),
            owners: HashMap::new(),
            journal: NodeGraphOwnershipJournal(HashMap::new()),
        }
        .reachable_filtered(start, options, ignore, allows, work)
    }

    /// Mirrors the source wrapper which validates first, then creates its own work guard.
    pub(crate) fn split_subgraphs(
        &mut self,
        source: ViewId,
        options: SplitOptions,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<ViewId>, SplitError> {
        let (views, _) = self.split_subgraphs_with_new_guard(source, options, cancellation)?;
        Ok(views)
    }

    pub(crate) fn split_subgraphs_with_new_guard(
        &mut self,
        source: ViewId,
        options: SplitOptions,
        cancellation: Cancellation<'_>,
    ) -> Result<(Vec<ViewId>, NodeGraphOwnershipJournal), SplitError> {
        self.validate_source_view(source, cancellation, STAGE)
            .map_err(SplitError::Preflight)?;
        let mut guard = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)?;
        self.split_with_guard(source, options, &mut guard)
    }

    /// Mirrors SplitSubgraphsTracked when the caller supplies the enclosing
    /// source operation's guard and has already validated the graph.
    ///
    /// New views and Graph references publish together. While preparing them,
    /// a later traversal sees references assigned by earlier traversals.
    pub(crate) fn split_subgraphs_tracked(
        &mut self,
        source: ViewId,
        options: SplitOptions,
        guard: &mut impl SplitWork,
    ) -> Result<(Vec<ViewId>, NodeGraphOwnershipJournal), SplitError> {
        guard.finish()?;
        self.split_with_guard(source, options, guard)
    }

    fn split_with_guard(
        &mut self,
        source: ViewId,
        options: SplitOptions,
        guard: &mut impl SplitWork,
    ) -> Result<(Vec<ViewId>, NodeGraphOwnershipJournal), SplitError> {
        let first = self.views.len();
        let staged = Split::new(self, source, guard)?.run(options, guard)?;
        let view_ids = (first..first + staged.views.len()).map(ViewId).collect();
        for (node, graph) in staged.owners {
            self.node_state[node].graph = Some(graph);
        }
        self.views.extend(staged.views);
        Ok((view_ids, staged.journal))
    }
}

struct Split<'a> {
    arena: &'a GraphArena,
    source: ViewId,
    views: Vec<GraphView>,
    owners: HashMap<usize, ViewId>,
    journal: NodeGraphOwnershipJournal,
}

struct StagedSplit {
    views: Vec<GraphView>,
    owners: HashMap<usize, ViewId>,
    journal: NodeGraphOwnershipJournal,
}

impl<'a> Split<'a> {
    fn new(
        arena: &'a GraphArena,
        source: ViewId,
        guard: &mut impl SplitWork,
    ) -> Result<Self, SplitError> {
        let source_nodes = &arena.view(source).nodes;
        let mut prior = HashMap::with_capacity(source_nodes.len());
        for &node in source_nodes {
            guard.step()?;
            prior.insert(node, arena.node_state[node].graph);
        }
        Ok(Self {
            arena,
            source,
            views: Vec::new(),
            owners: HashMap::with_capacity(source_nodes.len()),
            journal: NodeGraphOwnershipJournal(prior),
        })
    }

    fn run(
        mut self,
        options: SplitOptions,
        guard: &mut impl SplitWork,
    ) -> Result<StagedSplit, SplitError> {
        let source = self.arena.view(self.source);
        if !source.nodes.is_empty() {
            let mut fixed = Vec::new();
            for &node in &source.nodes {
                guard.step()?;
                if self.arena.ordered_graph.nodes[node]
                    .fixed_top_left
                    .is_some()
                {
                    fixed.push(node);
                }
            }
            if !fixed.is_empty() {
                let view = self.add_view();
                for node in fixed {
                    self.add_reachable(node, view, options, guard)?;
                }
            }
            for &node in &source.nodes {
                guard.step()?;
                if !self.owners.contains_key(&node) {
                    let view = self.add_view();
                    self.add_reachable(node, view, options, guard)?;
                }
            }
            let mut seen = HashSet::new();
            for &edge in &source.edges {
                guard.step()?;
                if !seen.insert(edge) {
                    continue;
                }
                let record = &self.arena.ordered_graph.edges[edge];
                let from = self.owners.get(&record.from).copied();
                let to = self.owners.get(&record.to).copied();
                if let Some(graph) = from {
                    self.staged_view_mut(graph).edges.push(edge);
                }
                if let Some(graph) = to
                    && Some(graph) != from
                {
                    self.staged_view_mut(graph).edges.push(edge);
                }
            }
            guard.finish()?;
        }
        Ok(StagedSplit {
            views: self.views,
            owners: self.owners,
            journal: self.journal,
        })
    }

    fn add_view(&mut self) -> ViewId {
        let id = ViewId(self.arena.views.len() + self.views.len());
        self.views
            .push(self.arena.empty_view_with_entities(self.source));
        id
    }

    fn staged_view_mut(&mut self, graph: ViewId) -> &mut GraphView {
        &mut self.views[graph.0 - self.arena.views.len()]
    }

    fn view(&self, graph: ViewId) -> &GraphView {
        match graph.0.checked_sub(self.arena.views.len()) {
            Some(index) => &self.views[index],
            None => self.arena.view(graph),
        }
    }

    fn owner(&self, node: usize) -> Option<ViewId> {
        self.owners
            .get(&node)
            .copied()
            .or(self.arena.node_state[node].graph)
    }

    fn add_reachable(
        &mut self,
        start: usize,
        graph: ViewId,
        options: SplitOptions,
        guard: &mut impl SplitWork,
    ) -> Result<(), SplitError> {
        for node in self.reachable(start, options, &[], guard)? {
            guard.step()?;
            if self.owners.contains_key(&node) {
                continue;
            }
            if !self.journal.0.contains_key(&node) {
                if self.journal.0.len() >= MAX_NODES {
                    return Err(SplitError::NodeOwnershipLimit);
                }
                self.journal
                    .0
                    .insert(node, self.arena.node_state[node].graph);
            }
            self.staged_view_mut(graph).nodes.push(node);
            self.owners.insert(node, graph);
        }
        Ok(())
    }

    fn reachable(
        &self,
        start: usize,
        options: SplitOptions,
        ignore: &[usize],
        guard: &mut impl SplitWork,
    ) -> Result<Vec<usize>, SplitError> {
        self.reachable_filtered(start, options, ignore, None, guard)
    }

    fn reachable_filtered<W: SplitWork>(
        &self,
        start: usize,
        options: SplitOptions,
        ignore: &[usize],
        allows: Option<&mut ReachabilityFilter<'_, W>>,
        guard: &mut W,
    ) -> Result<Vec<usize>, SplitError> {
        let start_view = self.owner(start).map(|id| self.view(id));
        let entities = || {
            let source = start_view.ok_or(SplitError::MissingOwner)?;
            Ok::<_, SplitError>(source.entities)
        };
        let mut pending = Queue::new(start, ignore, allows);
        let mut reached = Vec::new();
        let mut index = 0;
        while let Some(&node) = pending.nodes.get(index) {
            guard.step()?;
            index += 1;
            let is_tree = options.traverse_trees
                && entities()?.node_to_tree.is_some_and(|table| {
                    self.arena
                        .tables
                        .node_to_tree
                        .get(table)
                        .contains_key(&node)
                });
            if !is_tree {
                reached.push(node);
            }
            let record = &self.arena.ordered_graph.nodes[node];
            for &edge in &record.incident_edges {
                guard.step()?;
                pending.push(self.adjacent(node, edge), guard);
            }
            if options.traverse_trees {
                self.queue_trees(node, entities()?, &mut pending, guard)?;
            }
            if options.include_nears {
                self.queue_nears(node, start, &mut pending, guard)?;
                if self.arena.node_state[node].is_cluster_vessel {
                    for &member in self.cluster_members(entities()?, node) {
                        self.queue_nears(member, start, &mut pending, guard)?;
                    }
                }
            }
            if options.include_containers {
                let tables = entities()?;
                let state = &self.arena.node_state[node];
                if let Some(sequence) = state.sequence {
                    for &step in &self.arena.sequence_records[sequence.0].nodes {
                        guard.step()?;
                        pending.push(step, guard);
                    }
                }
                if state.is_cluster_vessel {
                    for &member in self.cluster_members(tables, node) {
                        guard.step()?;
                        pending.push(member, guard);
                    }
                }
                for &other in &start_view.ok_or(SplitError::MissingOwner)?.nodes {
                    guard.step()?;
                    if !pending.seen.contains(&other)
                        && (self.descends_from(node, other, guard)?
                            || self.descends_from(other, node, guard)?)
                    {
                        pending.push(other, guard);
                    }
                }
            }
        }
        Ok(reached)
    }

    fn cluster_members(&self, entities: GraphEntities, vessel: usize) -> &[usize] {
        let cluster = self.arena.tables.clusters.get(entities.clusters)[&vessel];
        &self.arena.cluster_records[cluster.0].nodes
    }

    fn adjacent(&self, node: usize, edge: usize) -> usize {
        let edge = &self.arena.ordered_graph.edges[edge];
        if edge.from == node {
            edge.to
        } else {
            edge.from
        }
    }

    fn queue_trees<W: SplitWork>(
        &self,
        node: usize,
        entities: GraphEntities,
        pending: &mut Queue<'_, '_, '_, W>,
        guard: &mut W,
    ) -> Result<(), SplitError> {
        let trees = self.arena.tables.trees.get(entities.trees);
        if let Some(trees) = trees.get(&Some(node)) {
            for tree in trees {
                guard.step()?;
                pending.push(self.arena.tree_records[tree.0].node, guard);
            }
        } else if let Some(tree) = entities
            .node_to_tree
            .and_then(|table| self.arena.tables.node_to_tree.get(table).get(&node))
        {
            let tree = &self.arena.tree_records[tree.0];
            let parent = if let Some(parent) = tree.parent {
                self.arena.tree_records[parent.0].node
            } else {
                let edge = tree.sentinel_edge.ok_or(SplitError::MissingTreeSentinel)?;
                self.adjacent(tree.node, edge)
            };
            pending.push(parent, guard);
            for child in &tree.children {
                guard.step()?;
                pending.push(self.arena.tree_records[child.0].node, guard);
            }
        }
        Ok(())
    }

    fn queue_nears<W: SplitWork>(
        &self,
        node: usize,
        start: usize,
        pending: &mut Queue<'_, '_, '_, W>,
        guard: &mut W,
    ) -> Result<(), SplitError> {
        let nodes = &self.arena.ordered_graph.nodes;
        let mut nears: Vec<_> = self.arena.node_state[node].nears.iter().copied().collect();
        nears.sort_unstable_by_key(|&near| nodes[near].id);
        for near in nears {
            guard.step()?;
            let state = &self.arena.node_state[near];
            let active_vessel = state
                .cluster
                .and_then(|cluster| self.arena.cluster_records[cluster.0].vessel)
                .filter(|&vessel| self.owner(vessel).is_some())
                .or_else(|| {
                    state
                        .sequence
                        .and_then(|sequence| self.arena.sequence_records[sequence.0].vessel)
                        .filter(|&vessel| self.owner(vessel).is_some())
                });
            let near = active_vessel.unwrap_or(near);
            if nodes[near].parent == nodes[start].parent {
                pending.push(near, guard);
            }
        }
        Ok(())
    }

    fn descends_from(
        &self,
        node: usize,
        ancestor: usize,
        guard: &mut impl SplitWork,
    ) -> Result<bool, SplitError> {
        let mut current = Some(node);
        loop {
            guard.step()?;
            let Some(node) = current else {
                return Ok(false);
            };
            if node == ancestor {
                return Ok(true);
            }
            let state = &self.arena.node_state[node];
            current = self.arena.ordered_graph.nodes[node]
                .parent
                .or_else(|| {
                    state
                        .cluster
                        .and_then(|cluster| self.arena.cluster_records[cluster.0].vessel)
                })
                .or_else(|| {
                    state
                        .sequence
                        .and_then(|sequence| self.arena.sequence_records[sequence.0].vessel)
                });
        }
    }
}

type ReachabilityFilter<'a, W> = dyn FnMut(usize, &mut W) -> bool + 'a;

struct Queue<'ignore, 'filter, 'object, W> {
    nodes: Vec<usize>,
    seen: HashSet<usize>,
    ignore: &'ignore [usize],
    allows: Option<&'filter mut ReachabilityFilter<'object, W>>,
}

impl<'ignore, 'filter, 'object, W> Queue<'ignore, 'filter, 'object, W> {
    fn new(
        start: usize,
        ignore: &'ignore [usize],
        allows: Option<&'filter mut ReachabilityFilter<'object, W>>,
    ) -> Self {
        Self {
            nodes: vec![start],
            seen: HashSet::from([start]),
            ignore,
            allows,
        }
    }

    fn push(&mut self, node: usize, guard: &mut W) {
        if self.ignore.contains(&node) {
            return;
        }
        if let Some(filter) = &mut self.allows
            && (self.seen.contains(&node) || !filter(node, guard))
        {
            return;
        }
        if self.seen.insert(node) {
            self.nodes.push(node);
        }
    }
}
