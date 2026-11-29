// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{rank,rank_graph,rank_queue}.go.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

use crate::Error;
use crate::layout_graph::source_hierarchy::WeightedEdge;
use crate::layout_graph::{MAX_EDGES, MAX_NODES};
use crate::limits::{
    Cancellation, OptimizationError, OptimizationErrorKind, OptimizationWorkGuard,
};

mod simplex;

#[derive(Debug)]
pub(in crate::layout_graph::source_hierarchy) enum RankError {
    Work(OptimizationError),
    Invalid,
    Invariant,
}

impl From<OptimizationError> for RankError {
    fn from(value: OptimizationError) -> Self {
        Self::Work(value)
    }
}

impl RankError {
    pub(super) fn into_layout_error(self) -> Error {
        match self {
            Self::Work(error) => match error.kind {
                OptimizationErrorKind::Cancelled(_) => Error::Cancelled,
                OptimizationErrorKind::ArithmeticOverflow | OptimizationErrorKind::Limit(_) => {
                    Error::WorkLimit
                }
                OptimizationErrorKind::MissingContext => Error::InvalidGraph,
            },
            Self::Invalid | Self::Invariant => Error::InvalidGraph,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::layout_graph::source_hierarchy) struct RawEdge {
    pub(in crate::layout_graph::source_hierarchy) id: i64,
    pub(in crate::layout_graph::source_hierarchy) nodes: [usize; 2],
    pub(in crate::layout_graph::source_hierarchy) arrows: [bool; 2],
    pub(in crate::layout_graph::source_hierarchy) weight: i64,
}

pub(in crate::layout_graph::source_hierarchy) struct RankGraph {
    pub(in crate::layout_graph::source_hierarchy) ids: Vec<i64>,
    pub(in crate::layout_graph::source_hierarchy) edges: Vec<RawEdge>,
    pub(in crate::layout_graph::source_hierarchy) incidence: Vec<Vec<usize>>,
}

impl RankGraph {
    pub(in crate::layout_graph::source_hierarchy) fn from_dag(
        ids: Vec<i64>,
        dag: Vec<WeightedEdge>,
        incidence_order: impl IntoIterator<Item = usize>,
    ) -> Self {
        let mut incidence = vec![Vec::new(); ids.len()];
        let edges: Vec<_> = dag
            .into_iter()
            .enumerate()
            .map(|(edge, weighted)| RawEdge {
                id: (edge + 1) as i64,
                nodes: weighted.owners,
                arrows: [false, true],
                weight: weighted.weight as i64,
            })
            .collect();
        for index in incidence_order {
            for node in edges[index].nodes {
                incidence[node].push(index);
            }
        }

        Self {
            ids,
            edges,
            incidence,
        }
    }
}

#[derive(Debug)]
pub(in crate::layout_graph::source_hierarchy) struct Ranking {
    pub(in crate::layout_graph::source_hierarchy) levels: Vec<usize>,
    pub(in crate::layout_graph::source_hierarchy) level_count: usize,
    pub(in crate::layout_graph::source_hierarchy) objective: i64,
}

#[derive(Clone, Copy)]
pub(super) struct Arc {
    from: usize,
    to: usize,
    weight: i64,
    id: i64,
}

impl Arc {
    fn other(self, node: usize) -> usize {
        if node == self.from {
            self.to
        } else {
            self.from
        }
    }

    fn span(self, levels: &[i64]) -> Result<i64, RankError> {
        levels[self.to]
            .checked_sub(levels[self.from])
            .ok_or(RankError::Invalid)
    }

    fn slack(self, levels: &[i64]) -> Result<i64, RankError> {
        let slack = self
            .span(levels)?
            .checked_sub(1)
            .ok_or(RankError::Invalid)?;
        if slack < 0 {
            Err(RankError::Invariant)
        } else {
            Ok(slack)
        }
    }
}

struct Problem {
    nodes: Vec<usize>,
    edges: Vec<Arc>,
    outgoing_start: Vec<usize>,
    pivot_order: Vec<usize>,
}

pub(in crate::layout_graph::source_hierarchy) fn with_limit(
    graph: &RankGraph,
    cancellation: Cancellation<'_>,
    limit: u64,
) -> Result<Ranking, RankError> {
    let mut work = OptimizationWorkGuard::new(cancellation, "RankDAG", limit)?;
    rank(graph, &mut work)
}

pub(in crate::layout_graph::source_hierarchy) fn rank(
    graph: &RankGraph,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Ranking, RankError> {
    let problem = Problem::prepare(graph, work)?;
    if problem.nodes.is_empty() {
        work.finish()?;
        return Ok(Ranking {
            levels: Vec::new(),
            level_count: 0,
            objective: 0,
        });
    }

    let mut levels = problem.longest_path(work)?;
    if problem.edges.is_empty() {
        work.finish()?;
        return Ok(Ranking {
            levels: vec![0],
            level_count: 1,
            objective: 0,
        });
    }

    let dual = simplex::solve(&problem, &mut levels, work)?;
    let result = problem.normalize(&levels, work)?;
    if result.objective != dual {
        return Err(RankError::Invariant);
    }
    work.finish()?;
    Ok(result)
}

impl Problem {
    fn prepare(graph: &RankGraph, work: &mut OptimizationWorkGuard<'_>) -> Result<Self, RankError> {
        if graph.ids.len() > MAX_NODES || graph.edges.len() > MAX_EDGES {
            return Err(RankError::Invalid);
        }
        let mut nodes: Vec<_> = (0..graph.ids.len()).collect();
        work.add_sort(nodes.len() as i64)?;
        nodes.sort_unstable_by_key(|&slot| graph.ids[slot]);
        let mut normalized = vec![0; nodes.len()];
        for (index, &slot) in nodes.iter().enumerate() {
            work.step()?;
            if index > 0 && graph.ids[nodes[index - 1]] == graph.ids[slot] {
                return Err(RankError::Invalid);
            }
            normalized[slot] = index;
        }

        let mut edges = Vec::with_capacity(graph.edges.len());
        let mut edge_ids = HashSet::with_capacity(graph.edges.len());
        let mut pairs = HashSet::with_capacity(graph.edges.len());
        for (slot, edge) in graph.edges.iter().enumerate() {
            work.step()?;
            let [Some(from), Some(to)] = edge.nodes.map(|node| normalized.get(node).copied())
            else {
                return Err(RankError::Invalid);
            };
            if from == to
                || edge.arrows != [false, true]
                || edge.weight <= 0
                || edge.weight > MAX_EDGES as i64
                || !edge_ids.insert(edge.id)
                || !pairs.insert([from, to])
            {
                return Err(RankError::Invalid);
            }
            edges.push((
                slot,
                Arc {
                    from,
                    to,
                    weight: edge.weight,
                    id: edge.id,
                },
            ));
        }
        work.add_sort(edges.len() as i64)?;
        edges.sort_unstable_by_key(|(_, edge)| (edge.from, edge.to, edge.id));
        Self::validate_incidence(graph, &nodes, &edges, work)?;

        let mut result = Self {
            outgoing_start: vec![0; nodes.len() + 1],
            pivot_order: Vec::with_capacity(edges.len()),
            edges: Vec::with_capacity(edges.len()),
            nodes,
        };
        for (_, edge) in edges {
            work.step()?;
            result.outgoing_start[edge.from + 1] += 1;
            result.edges.push(edge);
        }
        for node in 0..result.nodes.len() {
            work.step()?;
            result.outgoing_start[node + 1] += result.outgoing_start[node];
        }
        for index in 0..result.edges.len() {
            work.step()?;
            result.pivot_order.push(index);
        }
        work.add_sort(result.pivot_order.len() as i64)?;
        result
            .pivot_order
            .sort_unstable_by_key(|&edge| result.edges[edge].id);
        Ok(result)
    }

    fn validate_incidence(
        graph: &RankGraph,
        nodes: &[usize],
        edges: &[(usize, Arc)],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), RankError> {
        let mut counts = vec![[0, 0]; edges.len()];
        let mut total = 0;
        for &node in nodes {
            for &edge in graph.incidence.get(node).ok_or(RankError::Invalid)? {
                work.step()?;
                total += 1;
                if total > MAX_EDGES * 2 {
                    return Err(RankError::Invalid);
                }
                let [from, to] = graph.edges.get(edge).ok_or(RankError::Invalid)?.nodes;
                let side = if from == node {
                    0
                } else if to == node {
                    1
                } else {
                    return Err(RankError::Invalid);
                };
                counts[edge][side] += 1;
            }
        }
        for (slot, _) in edges {
            work.step()?;
            if counts[*slot] != [1, 1] {
                return Err(RankError::Invalid);
            }
        }
        if let Some(&first) = nodes.first().filter(|_| nodes.len() > 1) {
            let mut seen = vec![false; nodes.len()];
            seen[first] = true;
            let mut queue = vec![first];
            for i in 0.. {
                let Some(&node) = queue.get(i) else { break };
                for &edge in &graph.incidence[node] {
                    work.step()?;
                    let [from, to] = graph.edges[edge].nodes;
                    let peer = if from == node { to } else { from };
                    if !seen[peer] {
                        seen[peer] = true;
                        queue.push(peer);
                    }
                }
            }
            if queue.len() != nodes.len() {
                return Err(RankError::Invalid);
            }
        }
        Ok(())
    }

    fn longest_path(&self, work: &mut OptimizationWorkGuard<'_>) -> Result<Vec<i64>, RankError> {
        let mut indegree = vec![0; self.nodes.len()];
        for edge in &self.edges {
            work.step()?;
            indegree[edge.to] += 1;
        }
        let mut ready = BinaryHeap::with_capacity(self.nodes.len());
        for (node, degree) in indegree.iter().enumerate() {
            work.step()?;
            if *degree == 0 {
                ready.push(Reverse(node));
                work.step()?;
            }
        }

        let mut levels = vec![0_i64; self.nodes.len()];
        let mut visited = 0;
        while let Some(Reverse(node)) = ready.pop() {
            work.step()?;
            visited += 1;
            for edge in &self.edges[self.outgoing_start[node]..self.outgoing_start[node + 1]] {
                work.step()?;
                let candidate = levels[node].checked_add(1).ok_or(RankError::Invalid)?;
                levels[edge.to] = levels[edge.to].max(candidate);
                indegree[edge.to] -= 1;
                if indegree[edge.to] == 0 {
                    ready.push(Reverse(edge.to));
                    work.step()?;
                }
            }
        }
        if visited != self.nodes.len() {
            return Err(RankError::Invalid);
        }
        Ok(levels)
    }

    fn normalize(
        &self,
        levels: &[i64],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Ranking, RankError> {
        let mut min = i64::MAX;
        let mut max = i64::MIN;
        for &level in levels {
            work.step()?;
            min = min.min(level);
            max = max.max(level);
        }
        let mut primal = 0_i64;
        for &edge in &self.edges {
            work.step()?;
            let span = edge.span(levels)?;
            if span < 1 {
                return Err(RankError::Invariant);
            }
            let weighted = span.checked_mul(edge.weight).ok_or(RankError::Invalid)?;
            primal = primal.checked_add(weighted).ok_or(RankError::Invalid)?;
        }
        let level_count = max
            .checked_sub(min)
            .and_then(|range| range.checked_add(1))
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(RankError::Invalid)?;
        let mut normalized = vec![0; self.nodes.len()];
        for (&slot, &level) in self.nodes.iter().zip(levels) {
            work.step()?;
            normalized[slot] = level
                .checked_sub(min)
                .and_then(|level| usize::try_from(level).ok())
                .ok_or(RankError::Invalid)?;
        }
        Ok(Ranking {
            levels: normalized,
            level_count,
            objective: primal,
        })
    }
}
