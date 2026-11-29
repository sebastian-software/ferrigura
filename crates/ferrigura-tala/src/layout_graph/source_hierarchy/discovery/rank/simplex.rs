// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/rank_simplex.go.

use super::{OptimizationWorkGuard, Problem, RankError};

struct Simplex<'a> {
    problem: &'a Problem,
    incidence: Vec<Vec<usize>>,
    balance: Vec<i64>,
    scratch: Scratch,
}

struct Scratch {
    parent: Vec<Option<usize>>,
    parent_edge: Vec<Option<usize>>,
    order: Vec<usize>,
    stack: Vec<usize>,
    subtree_balance: Vec<i64>,
    cut: Vec<i64>,
    head: Vec<bool>,
    queue: Vec<usize>,
    computed_balance: Vec<i64>,
}

pub(super) fn solve(
    problem: &Problem,
    levels: &mut [i64],
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<i64, RankError> {
    let mut simplex = Simplex::new(problem, work)?;
    let mut tree = simplex.feasible_tree(levels, work)?;
    simplex.optimize(levels, &mut tree, work)?;
    simplex.certify(levels, &tree, work)
}

impl<'a> Simplex<'a> {
    fn new(problem: &'a Problem, work: &mut OptimizationWorkGuard<'_>) -> Result<Self, RankError> {
        let nodes = problem.nodes.len();
        let mut degree = vec![0; nodes];
        let mut balance = vec![0_i64; nodes];
        for edge in &problem.edges {
            work.step()?;
            degree[edge.from] += 1;
            degree[edge.to] += 1;
            balance[edge.from] = balance[edge.from]
                .checked_add(edge.weight)
                .ok_or(RankError::Invalid)?;
            balance[edge.to] = balance[edge.to]
                .checked_sub(edge.weight)
                .ok_or(RankError::Invalid)?;
        }
        let mut incidence = Vec::with_capacity(nodes);
        for count in degree {
            work.step()?;
            incidence.push(Vec::with_capacity(count));
        }
        for &index in &problem.pivot_order {
            work.step()?;
            let edge = problem.edges[index];
            incidence[edge.from].push(index);
            incidence[edge.to].push(index);
        }
        let mut total = 0_i64;
        for &amount in &balance {
            work.step()?;
            total = total.checked_add(amount).ok_or(RankError::Invalid)?;
        }
        if total != 0 {
            return Err(RankError::Invariant);
        }
        Ok(Self {
            problem,
            incidence,
            balance,
            scratch: Scratch {
                parent: vec![None; nodes],
                parent_edge: vec![None; nodes],
                order: Vec::with_capacity(nodes),
                stack: Vec::with_capacity(nodes),
                subtree_balance: vec![0; nodes],
                cut: vec![0; problem.edges.len()],
                head: vec![false; nodes],
                queue: Vec::with_capacity(nodes),
                computed_balance: vec![0; nodes],
            },
        })
    }

    fn feasible_tree(
        &self,
        levels: &mut [i64],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Vec<bool>, RankError> {
        let nodes = self.problem.nodes.len();
        let mut growth = TreeGrowth::new(nodes, self.problem.edges.len());
        growth.traverse(self, levels, work)?;
        let mut boundary = Vec::new();
        while growth.count < nodes {
            let mut min_slack = i64::MAX;
            boundary.clear();
            for &index in &self.problem.pivot_order {
                work.step()?;
                let edge = self.problem.edges[index];
                if growth.nodes[edge.from] == growth.nodes[edge.to] {
                    continue;
                }
                let slack = edge.slack(levels)?;
                if slack < min_slack {
                    min_slack = slack;
                    boundary.clear();
                }
                if slack == min_slack {
                    boundary.push(index);
                }
            }

            let index = *boundary.first().ok_or(RankError::Invariant)?;
            let selected = self.problem.edges[index];
            let tail_inside = growth.nodes[selected.from];
            let delta = if tail_inside {
                min_slack
            } else {
                min_slack.checked_neg().ok_or(RankError::Invalid)?
            };
            shift(levels, &growth.nodes, delta, work)?;

            // All boundary edges whose minimal slack decreased became tight.
            for &index in &boundary {
                work.step()?;
                let edge = self.problem.edges[index];
                let tail = growth.nodes[edge.from];
                if tail == growth.nodes[edge.to] || (min_slack != 0 && tail != tail_inside) {
                    continue;
                }
                if edge.slack(levels)? == 0 {
                    let outside = if tail { edge.to } else { edge.from };
                    growth.insert(index, outside);
                }
            }
            if growth.queue.is_empty() {
                return Err(RankError::Invariant);
            }
            growth.traverse(self, levels, work)?;
        }
        Ok(growth.edges)
    }

    fn optimize(
        &mut self,
        levels: &mut [i64],
        tree: &mut [bool],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), RankError> {
        loop {
            self.compute_cuts(tree, work)?;
            let mut leaving = None;
            for &edge in &self.problem.pivot_order {
                work.step()?;
                if tree[edge] && self.scratch.cut[edge] < 0 {
                    leaving = Some(edge);
                    break;
                }
            }
            let Some(leaving) = leaving else {
                return Ok(());
            };
            self.mark_head(tree, leaving, work)?;

            let mut entering = None;
            let mut min_slack = i64::MAX;
            let head = &self.scratch.head;
            for &index in &self.problem.pivot_order {
                work.step()?;
                let edge = self.problem.edges[index];
                if tree[index] || !head[edge.from] || head[edge.to] {
                    continue;
                }
                let slack = edge.slack(levels)?;
                if slack < min_slack {
                    min_slack = slack;
                    entering = Some(index);
                }
            }
            let entering = entering.ok_or(RankError::Invariant)?;
            shift(levels, head, min_slack, work)?;
            if self.problem.edges[entering].slack(levels)? != 0 {
                return Err(RankError::Invariant);
            }
            tree[leaving] = false;
            tree[entering] = true;
        }
    }

    fn compute_cuts(
        &mut self,
        tree: &[bool],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), RankError> {
        let nodes = self.problem.nodes.len();
        let mut tree_edges = 0;
        for &present in tree {
            work.step()?;
            tree_edges += usize::from(present);
        }
        if tree_edges != nodes - 1 {
            return Err(RankError::Invariant);
        }

        let scratch = &mut self.scratch;
        for (parent, edge) in scratch.parent.iter_mut().zip(&mut scratch.parent_edge) {
            work.step()?;
            *parent = None;
            *edge = None;
        }
        scratch.parent[0] = Some(0);
        scratch.order.clear();
        scratch.stack.clear();
        scratch.stack.push(0);
        while let Some(node) = scratch.stack.pop() {
            work.step()?;
            scratch.order.push(node);
            for &index in &self.incidence[node] {
                work.step()?;
                if !tree[index] || scratch.parent_edge[node] == Some(index) {
                    continue;
                }
                let other = self.problem.edges[index].other(node);
                if scratch.parent[other].is_some() {
                    return Err(RankError::Invariant);
                }
                scratch.parent[other] = Some(node);
                scratch.parent_edge[other] = Some(index);
                scratch.stack.push(other);
            }
        }
        if scratch.order.len() != nodes {
            return Err(RankError::Invariant);
        }
        for (subtree, &amount) in scratch.subtree_balance.iter_mut().zip(&self.balance) {
            work.step()?;
            *subtree = amount;
        }
        scratch.cut.fill(0);
        for &node in scratch.order[1..].iter().rev() {
            work.step()?;
            let index = scratch.parent_edge[node].ok_or(RankError::Invalid)?;
            let edge = self.problem.edges[index];
            let amount = scratch.subtree_balance[node];
            scratch.cut[index] = if edge.from == node {
                amount
            } else if edge.to == node {
                amount.checked_neg().ok_or(RankError::Invalid)?
            } else {
                return Err(RankError::Invalid);
            };
            let parent = scratch.parent[node].ok_or(RankError::Invalid)?;
            scratch.subtree_balance[parent] = scratch.subtree_balance[parent]
                .checked_add(amount)
                .ok_or(RankError::Invalid)?;
        }
        if scratch.subtree_balance[0] != 0 {
            return Err(RankError::Invariant);
        }
        Ok(())
    }

    fn mark_head(
        &mut self,
        tree: &[bool],
        leaving: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), RankError> {
        let scratch = &mut self.scratch;
        scratch.head.fill(false);
        scratch.queue.clear();
        let start = self.problem.edges[leaving].to;
        scratch.head[start] = true;
        scratch.queue.push(start);
        for cursor in 0.. {
            let Some(&node) = scratch.queue.get(cursor) else {
                break;
            };
            work.step()?;
            for &index in &self.incidence[node] {
                work.step()?;
                if index != leaving && tree[index] {
                    let other = self.problem.edges[index].other(node);
                    if !scratch.head[other] {
                        scratch.head[other] = true;
                        scratch.queue.push(other);
                    }
                }
            }
        }
        if scratch.queue.len() == self.problem.nodes.len() {
            return Err(RankError::Invariant);
        }
        Ok(())
    }

    fn certify(
        &mut self,
        levels: &[i64],
        tree: &[bool],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<i64, RankError> {
        self.compute_cuts(tree, work)?;
        let scratch = &mut self.scratch;
        scratch.computed_balance.fill(0);
        let mut dual = 0_i64;
        for (index, &edge) in self.problem.edges.iter().enumerate() {
            work.step()?;
            let flow = if tree[index] {
                let cut = scratch.cut[index];
                if cut < 0 || edge.span(levels)? != 1 {
                    return Err(RankError::Invariant);
                }
                cut
            } else {
                0
            };
            scratch.computed_balance[edge.from] = scratch.computed_balance[edge.from]
                .checked_add(flow)
                .ok_or(RankError::Invalid)?;
            scratch.computed_balance[edge.to] = scratch.computed_balance[edge.to]
                .checked_sub(flow)
                .ok_or(RankError::Invalid)?;
            dual = dual.checked_add(flow).ok_or(RankError::Invalid)?;
        }
        for (&actual, &expected) in scratch.computed_balance.iter().zip(&self.balance) {
            work.step()?;
            if actual != expected {
                return Err(RankError::Invariant);
            }
        }
        Ok(dual)
    }
}

struct TreeGrowth {
    nodes: Vec<bool>,
    edges: Vec<bool>,
    queue: Vec<usize>,
    count: usize,
}

impl TreeGrowth {
    fn new(nodes: usize, edges: usize) -> Self {
        let mut value = Self {
            nodes: vec![false; nodes],
            edges: vec![false; edges],
            queue: vec![0],
            count: 1,
        };
        value.nodes[0] = true;
        value
    }

    fn insert(&mut self, edge: usize, node: usize) {
        self.edges[edge] = true;
        self.nodes[node] = true;
        self.queue.push(node);
        self.count += 1;
    }

    fn traverse(
        &mut self,
        simplex: &Simplex<'_>,
        levels: &[i64],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), RankError> {
        for cursor in 0.. {
            let Some(&node) = self.queue.get(cursor) else {
                break;
            };
            work.step()?;
            for &index in &simplex.incidence[node] {
                work.step()?;
                let edge = simplex.problem.edges[index];
                let other = edge.other(node);
                if !self.nodes[other] && edge.slack(levels)? == 0 {
                    self.insert(index, other);
                }
            }
        }
        self.queue.clear();
        Ok(())
    }
}

fn shift(
    levels: &mut [i64],
    selected: &[bool],
    delta: i64,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<(), RankError> {
    for (level, &move_node) in levels.iter_mut().zip(selected) {
        work.step()?;
        if move_node {
            *level = level.checked_add(delta).ok_or(RankError::Invalid)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_graph::source_hierarchy::WeightedEdge;
    use crate::layout_graph::source_hierarchy::discovery::rank::RankGraph;
    use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

    fn graph(nodes: usize, edges: &[([usize; 2], usize)]) -> RankGraph {
        let edges: Vec<_> = edges
            .iter()
            .map(|&(owners, weight)| WeightedEdge { owners, weight })
            .collect();
        let order = 0..edges.len();
        RankGraph::from_dag((1..=nodes as i64).collect(), edges, order)
    }

    fn work() -> OptimizationWorkGuard<'static> {
        OptimizationWorkGuard::new(Cancellation::None, "RankDAG", MAX_OPTIMIZATION_WORK_UNITS)
            .unwrap()
    }

    fn weighted_diamond() -> RankGraph {
        graph(
            4,
            &[
                ([0, 1], 2),
                ([0, 2], 1),
                ([0, 3], 1),
                ([1, 3], 1),
                ([2, 3], 3),
            ],
        )
    }

    #[test]
    fn rank_simplex_independently_certifies_tree_flows() {
        let mut guard = work();
        let problem = Problem::prepare(&weighted_diamond(), &mut guard).unwrap();
        let mut levels = problem.longest_path(&mut guard).unwrap();
        let mut solver = Simplex::new(&problem, &mut guard).unwrap();
        let mut tree = solver.feasible_tree(&mut levels, &mut guard).unwrap();
        solver.optimize(&mut levels, &mut tree, &mut guard).unwrap();
        solver.compute_cuts(&tree, &mut guard).unwrap();
        for (index, edge) in problem.edges.iter().enumerate() {
            let flow = if tree[index] {
                solver.scratch.cut[index]
            } else {
                0
            };
            let expected = match [edge.from, edge.to] {
                [0, 1] => 4,
                [1, 3] => 3,
                [2, 3] => 2,
                _ => 0,
            };
            assert_eq!(flow, expected, "{} → {}", edge.from, edge.to);
        }
        assert_eq!(solver.certify(&levels, &tree, &mut guard).unwrap(), 9);
    }

    #[test]
    fn rank_simplex_rejects_a_feasible_but_nonoptimal_certificate() {
        let mut guard = work();
        let problem = Problem::prepare(&weighted_diamond(), &mut guard).unwrap();
        let mut levels = problem.longest_path(&mut guard).unwrap();
        let mut solver = Simplex::new(&problem, &mut guard).unwrap();
        let tree = solver.feasible_tree(&mut levels, &mut guard).unwrap();
        assert!(matches!(
            solver.certify(&levels, &tree, &mut guard),
            Err(RankError::Invariant)
        ));
    }

    #[test]
    fn bland_order_uses_the_first_tied_entering_edge_in_a_degenerate_pivot() {
        let mut guard = work();
        let graph = graph(
            5,
            &[
                ([0, 1], 1),
                ([0, 2], 1),
                ([1, 3], 1),
                ([1, 4], 1),
                ([2, 3], 2),
                ([2, 4], 2),
            ],
        );
        let problem = Problem::prepare(&graph, &mut guard).unwrap();
        let mut levels = problem.longest_path(&mut guard).unwrap();
        let before = levels.clone();
        let mut solver = Simplex::new(&problem, &mut guard).unwrap();
        let mut tree = solver.feasible_tree(&mut levels, &mut guard).unwrap();
        solver.compute_cuts(&tree, &mut guard).unwrap();
        let leaving = problem
            .pivot_order
            .iter()
            .copied()
            .find(|&index| tree[index] && solver.scratch.cut[index] < 0)
            .unwrap();
        assert_eq!(problem.edges[leaving].id, 2);
        solver.mark_head(&tree, leaving, &mut guard).unwrap();
        let mut eligible = Vec::new();
        for &index in &problem.pivot_order {
            let edge = problem.edges[index];
            if !tree[index]
                && solver.scratch.head[edge.from]
                && !solver.scratch.head[edge.to]
                && edge.slack(&levels).unwrap() == 0
            {
                eligible.push(edge.id);
            }
        }
        assert_eq!(eligible, [5, 6]);
        solver.optimize(&mut levels, &mut tree, &mut guard).unwrap();
        assert_eq!(levels, before);
        for (index, edge) in problem.edges.iter().enumerate() {
            match edge.id {
                5 => assert!(tree[index]),
                6 => assert!(!tree[index]),
                _ => {}
            }
        }
        solver.certify(&levels, &tree, &mut guard).unwrap();
    }
}
