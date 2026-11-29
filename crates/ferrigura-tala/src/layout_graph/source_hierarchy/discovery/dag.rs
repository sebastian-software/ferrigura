// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/discovery.go.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use super::{GraphArena, ViewId, rank::RankGraph};
use crate::Error;
use crate::layout_graph::LayoutNode;
use crate::layout_graph::source_hierarchy::WeightedEdge;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

const STAGES: [&str; 4] = [
    "MakeSimpleDAG",
    "FindCycleEdges",
    "ReverseEdges",
    "RemoveDuplicateEdges",
];

pub(in crate::layout_graph::source_hierarchy) struct DagWork<'a> {
    pub(super) cancellation: Cancellation<'a>,
    pub(in crate::layout_graph::source_hierarchy) limits: [i64; 4],
    pub(in crate::layout_graph::source_hierarchy) used: [i64; 4],
}

impl<'a> DagWork<'a> {
    pub(in crate::layout_graph::source_hierarchy) fn new(cancellation: Cancellation<'a>) -> Self {
        Self {
            cancellation,
            limits: [MAX_ENGINE_WORK_UNITS; 4],
            used: [0; 4],
        }
    }

    fn stage<T>(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut WorkGuard<'_>) -> Result<T, DagError>,
    ) -> Result<T, DagError> {
        let mut guard = WorkGuard::new(self.cancellation, STAGES[index], self.limits[index])?;
        let result = f(&mut guard).and_then(|result| {
            guard.finish()?;
            Ok(result)
        });
        self.used[index] = guard.used();
        result
    }
}

#[derive(Debug)]
pub(in crate::layout_graph::source_hierarchy) enum DagError {
    Work(WorkError),
    Invalid,
}

impl From<WorkError> for DagError {
    fn from(value: WorkError) -> Self {
        Self::Work(value)
    }
}

impl DagError {
    pub(super) fn into_layout_error(self) -> Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::Invalid => Error::InvalidGraph,
        }
    }
}

struct Directed {
    edges: Vec<[usize; 2]>,
    weights: Vec<usize>,
    incidence: Vec<Vec<usize>>,
}

impl Directed {
    fn new(nodes: usize) -> Self {
        Self {
            edges: Vec::new(),
            weights: Vec::new(),
            incidence: vec![Vec::new(); nodes],
        }
    }

    fn connect(&mut self, [from, to]: [usize; 2], weight: usize) {
        let index = self.edges.len();
        self.edges.push([from, to]);
        self.weights.push(weight);
        self.incidence[from].push(index);
        self.incidence[to].push(index);
    }
}

#[derive(Debug)]
pub(in crate::layout_graph::source_hierarchy) struct PreparedDag<'a> {
    node_slots: &'a [usize],
    source_nodes: &'a [LayoutNode],
    pub(in crate::layout_graph::source_hierarchy) edges: Vec<WeightedEdge>,
    incidence_order: Vec<usize>,
}

impl PreparedDag<'_> {
    pub(in crate::layout_graph::source_hierarchy) fn source_nodes(
        &self,
    ) -> impl Iterator<Item = &LayoutNode> {
        self.node_slots.iter().map(|&node| &self.source_nodes[node])
    }

    pub(in crate::layout_graph::source_hierarchy) fn into_rank_graph(self) -> RankGraph {
        let ids = self.source_nodes().map(|node| node.id).collect();
        RankGraph::from_dag(ids, self.edges, self.incidence_order)
    }
}

/// Constructs the source weighted, canonically numbered DAG from the
/// localized arena view. Every phase owns its original Go work guard.
pub(in crate::layout_graph::source_hierarchy) fn prepare<'a>(
    arena: &'a GraphArena,
    view: ViewId,
    work: &mut DagWork<'_>,
) -> Result<PreparedDag<'a>, DagError> {
    let mut outer = WorkGuard::new(work.cancellation, STAGES[0], work.limits[0])?;
    let result = build(arena, view, work, &mut outer).and_then(|edges| {
        outer.finish()?;
        Ok(edges)
    });
    work.used[0] = outer.used();
    result.map(|(edges, incidence_order)| PreparedDag {
        node_slots: &arena.view(view).nodes,
        source_nodes: &arena.ordered_graph.nodes,
        edges,
        incidence_order,
    })
}

fn build(
    arena: &GraphArena,
    view: ViewId,
    work: &mut DagWork<'_>,
    outer: &mut WorkGuard<'_>,
) -> Result<(Vec<WeightedEdge>, Vec<usize>), DagError> {
    let active = arena.view(view);
    let mut dag = Directed::new(active.nodes.len());
    let mut index = HashMap::with_capacity(active.nodes.len());
    let mut ids = Vec::with_capacity(active.nodes.len());
    for (slot, &node) in active.nodes.iter().enumerate() {
        outer.step()?;
        ids.push(arena.ordered_graph.nodes[node].id);
        index.insert(node, slot);
    }
    let mut neutral = Vec::new();
    for &edge in &active.edges {
        outer.step()?;
        let edge = &arena.ordered_graph.edges[edge];
        if !super::is_structural_edge(edge) {
            continue;
        }
        let from = *index.get(&edge.from).ok_or(DagError::Invalid)?;
        let to = *index.get(&edge.to).ok_or(DagError::Invalid)?;
        match (edge.source_arrow, edge.target_arrow) {
            (true, false) => dag.connect([to, from], 1),
            (false, true) => dag.connect([from, to], 1),
            _ => neutral.push([from, to]),
        }
    }

    let reverse = work.stage(1, |guard| dag.find_cycle_edges(&ids, guard))?;
    work.stage(2, |guard| {
        for _ in &reverse {
            guard.step()?;
        }
        Ok(())
    })?;
    for edge in reverse {
        dag.edges[edge].swap(0, 1);
    }

    if !neutral.is_empty() {
        let rank = dag.topological_order(&ids, outer)?;
        for mut pair in neutral {
            outer.step()?;
            if rank[pair[0]] > rank[pair[1]] {
                pair.swap(0, 1);
            }
            dag.connect(pair, 1);
        }
    }
    let edges = work.stage(3, |guard| dag.combine_duplicates(guard))?;
    charge_sort(outer, edges.len())?;
    let mut order: Vec<_> = edges.into_iter().enumerate().collect();
    order.sort_unstable_by_key(|(_, edge)| edge.owners.map(|slot| ids[slot]));
    let mut incidence_order = vec![0; order.len()];
    let mut canonical = Vec::with_capacity(order.len());
    for (slot, (occurrence, edge)) in order.into_iter().enumerate() {
        // The final edge ID follows the sorted slot, but adjacency still
        // follows the order in which duplicate removal retained each edge.
        outer.step()?;
        incidence_order[occurrence] = slot;
        canonical.push(edge);
    }
    Ok((canonical, incidence_order))
}

fn charge_sort(guard: &mut WorkGuard<'_>, len: usize) -> Result<(), DagError> {
    if len > 1 {
        guard.add((len as i64) * i64::from((len - 1).ilog2() + 1))?;
    }
    Ok(())
}

impl Directed {
    fn first_pass(&self, work: &mut WorkGuard<'_>) -> Result<Option<Vec<usize>>, DagError> {
        let mut finish = Vec::with_capacity(self.incidence.len());
        let mut color = vec![0; self.incidence.len()];
        let mut stack = Vec::new();
        let mut has_cycle = false;
        for node in 0..color.len() {
            work.step()?;
            if color[node] != 0 {
                continue;
            }
            color[node] = 1;
            stack.push((node, 0));
            while let Some((current, next)) = stack.last_mut() {
                work.step()?;
                let Some(&edge) = self.incidence[*current].get(*next) else {
                    color[*current] = 2;
                    finish.push(*current);
                    stack.pop();
                    continue;
                };
                *next += 1;
                let [from, to] = self.edges[edge];
                if from == *current {
                    match color[to] {
                        0 => {
                            color[to] = 1;
                            stack.push((to, 0));
                        }
                        1 => has_cycle = true,
                        _ => {}
                    }
                }
            }
        }
        Ok(has_cycle.then_some(finish))
    }

    fn find_cycle_edges(
        &self,
        ids: &[i64],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, DagError> {
        let Some(finish) = self.first_pass(work)? else {
            return Ok(Vec::new());
        };
        let mut membership = vec![None; self.incidence.len()];
        let mut components = Vec::new();
        let mut queue = Vec::new();
        for root in finish.into_iter().rev() {
            work.step()?;
            if membership[root].is_some() {
                continue;
            }
            let id = components.len();
            components.push(Vec::new());
            membership[root] = Some(id);
            queue.clear();
            queue.push(root);
            for index in 0.. {
                let Some(&node) = queue.get(index) else {
                    break;
                };
                for &edge in &self.incidence[node] {
                    work.step()?;
                    let [from, to] = self.edges[edge];
                    if to == node && membership[from].is_none() {
                        membership[from] = Some(id);
                        queue.push(from);
                    }
                }
            }
        }
        for (edge, &[from, to]) in self.edges.iter().enumerate() {
            work.step()?;
            if membership[from] == membership[to] {
                components[membership[from].ok_or(DagError::Invalid)?].push(edge);
            }
        }
        let mut reverse = Vec::new();
        for edges in components {
            work.step()?;
            if !edges.is_empty() {
                Feedback::mark(self, ids, &edges, &mut reverse, work)?;
            }
        }
        Ok(reverse)
    }

    fn topological_order(
        &self,
        ids: &[i64],
        guard: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, DagError> {
        charge_sort(guard, ids.len())?;
        let mut nodes: Vec<_> = (0..ids.len()).collect();
        nodes.sort_unstable_by_key(|&slot| ids[slot]);
        for _ in &nodes {
            guard.step()?;
        }
        let mut incoming = vec![0; nodes.len()];
        for &[_from, to] in &self.edges {
            guard.step()?;
            incoming[to] += 1;
        }
        let mut ready = BinaryHeap::new();
        for &node in &nodes {
            guard.step()?;
            if incoming[node] == 0 {
                ready.push(Reverse((ids[node], node)));
            }
        }
        let mut rank = vec![0; ids.len()];
        let mut visited = 0;
        while let Some(Reverse((_, node))) = ready.pop() {
            guard.step()?;
            rank[node] = visited;
            visited += 1;
            for &edge in &self.incidence[node] {
                guard.step()?;
                let [from, to] = self.edges[edge];
                if from == node {
                    incoming[to] -= 1;
                    if incoming[to] == 0 {
                        ready.push(Reverse((ids[to], to)));
                    }
                }
            }
        }
        if visited != ids.len() {
            return Err(DagError::Invalid);
        }
        Ok(rank)
    }

    fn combine_duplicates(&self, work: &mut WorkGuard<'_>) -> Result<Vec<WeightedEdge>, DagError> {
        let mut retained: HashMap<[usize; 2], usize> = HashMap::new();
        let mut unique = Vec::<WeightedEdge>::with_capacity(self.edges.len());
        for (&owners, &weight) in self.edges.iter().zip(&self.weights) {
            work.step()?;
            if let Some(&slot) = retained.get(&owners) {
                unique[slot].weight += weight;
            } else {
                retained.insert(owners, unique.len());
                unique.push(WeightedEdge { owners, weight });
            }
        }
        Ok(unique)
    }
}

#[derive(Default)]
struct Adjacency {
    incoming: HashSet<usize>,
    outgoing: HashSet<usize>,
}

impl Adjacency {
    fn isolated(&self) -> bool {
        self.incoming.is_empty() && self.outgoing.is_empty()
    }
}

struct Feedback<'a> {
    graph: &'a Directed,
    alive: HashMap<usize, Adjacency>,
    order: Vec<usize>,
}

impl<'a> Feedback<'a> {
    fn mark(
        graph: &'a Directed,
        ids: &[i64],
        edges: &[usize],
        reverse: &mut Vec<usize>,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), DagError> {
        let mut alive = HashMap::<usize, Adjacency>::new();
        for &edge in edges {
            guard.step()?;
            let [from, to] = graph.edges[edge];
            alive.entry(from).or_default().outgoing.insert(edge);
            alive.entry(to).or_default().incoming.insert(edge);
        }
        let mut order: Vec<_> = alive.keys().copied().collect();
        charge_sort(guard, order.len())?;
        order.sort_unstable_by_key(|&node| ids[node]);
        let mut state = Self {
            graph,
            alive,
            order,
        };
        while !state.alive.is_empty() {
            guard.step()?;
            state.prune_terminals(true, guard)?;
            state.prune_terminals(false, guard)?;
            if !state.alive.is_empty() {
                let pivot = state.pivot(guard)?;
                let previous = std::mem::take(
                    &mut state
                        .alive
                        .get_mut(&pivot)
                        .ok_or(DagError::Invalid)?
                        .incoming,
                );
                for edge in previous {
                    guard.step()?;
                    reverse.push(edge);
                    let [from, _] = graph.edges[edge];
                    state
                        .alive
                        .get_mut(&from)
                        .ok_or(DagError::Invalid)?
                        .outgoing
                        .remove(&edge);
                }
                state.prune(pivot, guard)?;
            }
        }
        Ok(())
    }

    fn pivot(&self, guard: &mut WorkGuard<'_>) -> Result<usize, DagError> {
        let mut best: Option<(usize, (isize, usize))> = None;
        for &node in &self.order {
            guard.step()?;
            let Some(edges) = self.alive.get(&node) else {
                continue;
            };
            let incoming = edges.incoming.len();
            let outgoing = edges.outgoing.len();
            let current = (outgoing as isize - incoming as isize, incoming + outgoing);
            if best.is_none_or(|(_, key)| current > key) {
                best = Some((node, current));
            }
        }
        best.map(|(node, _)| node).ok_or(DagError::Invalid)
    }

    fn prune_terminals(&mut self, sinks: bool, guard: &mut WorkGuard<'_>) -> Result<(), DagError> {
        loop {
            let mut pruned = false;
            for index in 0..self.order.len() {
                guard.step()?;
                let node = self.order[index];
                if self.alive.get(&node).is_some_and(|edges| {
                    if sinks {
                        edges.outgoing.is_empty()
                    } else {
                        edges.incoming.is_empty()
                    }
                }) {
                    pruned = true;
                    self.prune(node, guard)?;
                }
            }
            if !pruned {
                return Ok(());
            }
        }
    }

    fn prune(&mut self, node: usize, guard: &mut WorkGuard<'_>) -> Result<(), DagError> {
        let edges = self.alive.remove(&node).ok_or(DagError::Invalid)?;
        for (edges, outgoing) in [(edges.incoming, false), (edges.outgoing, true)] {
            for edge in edges {
                guard.step()?;
                let [from, to] = self.graph.edges[edge];
                let peer = if outgoing { to } else { from };
                let adjacency = self.alive.get_mut(&peer).ok_or(DagError::Invalid)?;
                if outgoing {
                    adjacency.incoming.remove(&edge);
                } else {
                    adjacency.outgoing.remove(&edge);
                }
                if adjacency.isolated() {
                    self.alive.remove(&peer);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::go_rand::GoRand;

    #[test]
    fn cycle_feedback_work_is_independent_of_map_order() {
        for seed in 0..60 {
            let mut rng = GoRand::new(seed);
            let count = 8 + rng.int31n(24);
            let ids: Vec<_> = (1..=count as i64).collect();
            let mut graph = Directed::new(count);
            let mut link = 0;
            while link < count + rng.int31n(2 * count) {
                link += 1;
                let from = rng.int31n(count);
                let to = rng.int31n(count);
                if from != to {
                    graph.connect([from, to], 1);
                }
            }
            let mut expected = None;
            for run in 0..8 {
                let mut work =
                    WorkGuard::new(Cancellation::None, STAGES[1], MAX_ENGINE_WORK_UNITS).unwrap();
                let feedback = graph.find_cycle_edges(&ids, &mut work).unwrap();
                work.finish().unwrap();
                let mut keys: Vec<_> = feedback.into_iter().map(|slot| graph.edges[slot]).collect();
                keys.sort_unstable();
                let observed = (work.used(), keys);
                if let Some(expected) = &expected {
                    assert_eq!(&observed, expected, "seed {seed}, pass {run}");
                } else {
                    expected = Some(observed);
                }
            }
        }
    }
}

#[cfg(test)]
mod rank_preparation_tests {
    use super::*;
    use crate::layout_graph::source_hierarchy::discovery::rank;
    use crate::layout_graph::source_hierarchy::tests::authored_hierarchy_fixture;
    use crate::limits::MAX_OPTIMIZATION_WORK_UNITS;

    fn fixture(count: usize, pairs: &[[usize; 2]]) -> GraphArena {
        let bodies: Vec<_> = (1..=count as i64).map(|id| (id, 1.0, 1.0)).collect();
        let links: Vec<_> = pairs
            .iter()
            .map(|pair| pair.map(|slot| (slot + 1) as i64))
            .collect();
        authored_hierarchy_fixture(&bodies, &links, &[])
    }

    fn ranks(arena: &GraphArena) -> Vec<usize> {
        let view = arena.root();
        let prepared = prepare(arena, view, &mut DagWork::new(Cancellation::None)).unwrap();
        let nodes = &arena.view(view).nodes;
        let rank = rank::with_limit(
            &prepared.into_rank_graph(),
            Cancellation::None,
            MAX_OPTIMIZATION_WORK_UNITS,
        )
        .unwrap();
        let mut authored = vec![0; nodes.len()];
        for (&node, level) in nodes.iter().zip(rank.levels) {
            authored[node] = level;
        }
        authored
    }

    #[test]
    fn feedback_preserves_the_bridge_between_cycles() {
        let pairs = [[0, 1], [1, 0], [2, 3], [3, 2], [2, 3], [2, 3], [0, 2]];
        let mut graph = Directed::new(4);
        for pair in pairs {
            graph.connect(pair, 1);
        }
        let mut work =
            WorkGuard::new(Cancellation::None, STAGES[1], MAX_ENGINE_WORK_UNITS).unwrap();
        let feedback = graph.find_cycle_edges(&[1, 2, 3, 4], &mut work).unwrap();
        assert_eq!(feedback.len(), 2);
        assert!(!feedback.contains(&6));
        let levels = ranks(&fixture(4, &pairs));
        assert!(levels[0] < levels[2]);
    }

    #[test]
    fn neutral_edges_preserve_declared_directed_precedence() {
        for arrows in [false, true] {
            let mut arena = fixture(4, &[[0, 1], [0, 2], [3, 0], [1, 2], [1, 3]]);
            for edge in &mut arena.ordered_graph.edges[3..] {
                edge.source_arrow = arrows;
                edge.target_arrow = arrows;
            }
            let first = ranks(&arena);
            assert!(first[3] < first[0] && first[0] < first[1] && first[0] < first[2]);
            for edge in &mut arena.ordered_graph.edges[3..] {
                std::mem::swap(&mut edge.from, &mut edge.to);
            }
            let view = arena.root();
            arena.view_mut(view).edges.reverse();
            assert_eq!(first, ranks(&arena));
        }
    }

    #[test]
    fn prepared_rank_results_ignore_edge_order() {
        let mut arena = fixture(
            7,
            &[
                [0, 1],
                [0, 4],
                [0, 5],
                [0, 6],
                [1, 5],
                [2, 3],
                [2, 5],
                [3, 4],
                [5, 6],
            ],
        );
        let first = ranks(&arena);
        let view = arena.root();
        let original = arena.view(view).edges.clone();
        arena.view_mut(view).edges = [4, 2, 7, 6, 1, 3, 0, 5, 8]
            .map(|index| original[index])
            .to_vec();
        arena.view_mut(view).nodes.reverse();
        for record in &mut arena.ordered_graph.nodes {
            record.incident_edges.reverse();
        }
        assert_eq!(first, ranks(&arena));
    }
}

#[cfg(test)]
mod named;
