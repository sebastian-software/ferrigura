// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/hierarchy/rank{,_graph,_simplex}.go.
// Network simplex as described by Gansner, Koutsofios, North and Vo (1993).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::Error;
use crate::layout_graph::source_hierarchy::WeightedEdge;

const MAX_WORK: usize = 250_000_000;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ranking {
    pub(crate) levels: Vec<usize>,
    pub(crate) objective: i64,
}

#[derive(Clone, Copy)]
struct Arc {
    from: usize,
    to: usize,
    weight: i64,
}

impl Arc {
    fn other(self, node: usize) -> usize {
        if self.from == node {
            self.to
        } else {
            self.from
        }
    }

    fn slack(self, levels: &[i64]) -> Result<i64, Error> {
        levels[self.to]
            .checked_sub(levels[self.from])
            .and_then(|span| span.checked_sub(1))
            .filter(|&slack| slack >= 0)
            .ok_or(Error::InvalidGraph)
    }
}

struct Problem {
    arcs: Vec<Arc>,
    incidence: Vec<Vec<usize>>,
    balance: Vec<i64>,
}

pub(crate) fn rank(ids: &[i64], edges: &[WeightedEdge]) -> Result<Ranking, Error> {
    let mut work = MAX_WORK;
    let mut identity: Vec<_> = (0..ids.len()).collect();
    identity.sort_unstable_by_key(|&node| ids[node]);
    if identity.windows(2).any(|pair| ids[pair[0]] == ids[pair[1]]) {
        return Err(Error::InvalidGraph);
    }
    let mut remap = vec![0; ids.len()];
    for (index, &authored) in identity.iter().enumerate() {
        remap[authored] = index;
    }
    let mut problem = Problem {
        arcs: Vec::with_capacity(edges.len()),
        incidence: vec![Vec::new(); ids.len()],
        balance: vec![0; ids.len()],
    };
    for edge in edges {
        let [from, to] = edge.owners.map(|owner| remap.get(owner).copied());
        let (Some(from), Some(to)) = (from, to) else {
            return Err(Error::InvalidGraph);
        };
        if from == to || edge.weight == 0 {
            return Err(Error::InvalidGraph);
        }
        let weight = i64::try_from(edge.weight).map_err(|_| Error::InvalidGraph)?;
        for endpoint in [from, to] {
            problem.incidence[endpoint].push(problem.arcs.len());
        }
        problem.arcs.push(Arc { from, to, weight });
        problem.balance[from] = problem.balance[from]
            .checked_add(weight)
            .ok_or(Error::InvalidGraph)?;
        problem.balance[to] = problem.balance[to]
            .checked_sub(weight)
            .ok_or(Error::InvalidGraph)?;
    }
    let mut levels = problem.longest_path(&mut work)?;
    if ids.len() <= 1 {
        return Ok(Ranking {
            levels: vec![0; ids.len()],
            objective: 0,
        });
    }
    let mut basis = problem.feasible_tree(&mut levels, &mut work)?;
    let cuts = problem.optimize(&mut levels, &mut basis, &mut work)?;
    let objective = problem.certify(&levels, &basis, &cuts, &mut work)?;
    let minimum = *levels.iter().min().ok_or(Error::InvalidGraph)?;
    let levels = remap
        .iter()
        .map(|&node| {
            let rank = levels[node]
                .checked_sub(minimum)
                .ok_or(Error::InvalidGraph)?;
            usize::try_from(rank).map_err(|_| Error::InvalidGraph)
        })
        .collect::<Result<_, _>>()?;
    Ok(Ranking { levels, objective })
}

impl Problem {
    fn longest_path(&self, work: &mut usize) -> Result<Vec<i64>, Error> {
        let mut incoming = vec![0; self.balance.len()];
        for edge in &self.arcs {
            incoming[edge.to] += 1;
        }
        let mut ready: BinaryHeap<_> = incoming
            .iter()
            .enumerate()
            .filter_map(|(index, &count)| (count == 0).then_some(Reverse(index)))
            .collect();
        let mut levels = vec![0_i64; incoming.len()];
        let mut visited = 0;
        while let Some(Reverse(node)) = ready.pop() {
            visited += 1;
            charge(work, 1 + self.incidence[node].len())?;
            for &edge in &self.incidence[node] {
                let arc = self.arcs[edge];
                if arc.from == node {
                    levels[arc.to] = levels[arc.to].max(levels[node] + 1);
                    incoming[arc.to] -= 1;
                    if incoming[arc.to] == 0 {
                        ready.push(Reverse(arc.to));
                    }
                }
            }
        }
        if visited != incoming.len() {
            return Err(Error::InvalidGraph);
        }
        Ok(levels)
    }

    fn feasible_tree(&self, levels: &mut [i64], work: &mut usize) -> Result<Vec<bool>, Error> {
        let mut basis = vec![false; self.arcs.len()];
        let mut in_tree = vec![false; levels.len()];
        in_tree[0] = true;
        let mut queue = vec![0];
        let mut count = 1;
        loop {
            count += self.grow_tight(levels, &mut basis, &mut in_tree, &mut queue, work)?;
            if count == levels.len() {
                return Ok(basis);
            }
            let mut minimum = i64::MAX;
            let mut boundary = Vec::new();
            for (index, &arc) in self.arcs.iter().enumerate() {
                charge(work, 1)?;
                if in_tree[arc.from] == in_tree[arc.to] {
                    continue;
                }
                let slack = arc.slack(levels)?;
                if slack < minimum {
                    minimum = slack;
                    boundary.clear();
                }
                if slack == minimum {
                    boundary.push(index);
                }
            }
            let selected = self.arcs[*boundary.first().ok_or(Error::InvalidGraph)?];
            let grows_forward = in_tree[selected.from];
            let delta = if grows_forward { minimum } else { -minimum };
            shift(levels, &in_tree, delta, work)?;
            for edge in boundary {
                charge(work, 1)?;
                let arc = self.arcs[edge];
                let from = in_tree[arc.from];
                if from == in_tree[arc.to]
                    || minimum != 0 && from != grows_forward
                    || arc.slack(levels)? != 0
                {
                    continue;
                }
                let outside = if from { arc.to } else { arc.from };
                basis[edge] = true;
                in_tree[outside] = true;
                queue.push(outside);
                count += 1;
            }
            if queue.is_empty() {
                return Err(Error::InvalidGraph);
            }
        }
    }

    fn grow_tight(
        &self,
        levels: &[i64],
        basis: &mut [bool],
        in_tree: &mut [bool],
        queue: &mut Vec<usize>,
        work: &mut usize,
    ) -> Result<usize, Error> {
        let first_count = queue.len();
        let mut next = 0;
        while let Some(&node) = queue.get(next) {
            next += 1;
            charge(work, 1 + self.incidence[node].len())?;
            for &edge in &self.incidence[node] {
                let arc = self.arcs[edge];
                let peer = arc.other(node);
                if !in_tree[peer] && arc.slack(levels)? == 0 {
                    basis[edge] = true;
                    in_tree[peer] = true;
                    queue.push(peer);
                }
            }
        }
        let added = queue.len() - first_count;
        queue.clear();
        Ok(added)
    }

    fn optimize(
        &self,
        levels: &mut [i64],
        basis: &mut [bool],
        work: &mut usize,
    ) -> Result<Vec<i64>, Error> {
        loop {
            let cuts = self.cut_values(basis, work)?;
            // Bland's rule uses the canonical prepared edge order on both ties.
            let Some(leaving) = basis
                .iter()
                .zip(&cuts)
                .position(|(&tree, &cut)| tree && cut < 0)
            else {
                return Ok(cuts);
            };
            let head = self.head_component(basis, leaving, work)?;
            let mut entering = None;
            let mut minimum = i64::MAX;
            for (index, &arc) in self.arcs.iter().enumerate() {
                charge(work, 1)?;
                if basis[index] || !head[arc.from] || head[arc.to] {
                    continue;
                }
                let slack = arc.slack(levels)?;
                if slack < minimum {
                    entering = Some(index);
                    minimum = slack;
                }
            }
            let entering = entering.ok_or(Error::InvalidGraph)?;
            shift(levels, &head, minimum, work)?;
            if self.arcs[entering].slack(levels)? != 0 {
                return Err(Error::InvalidGraph);
            }
            basis[leaving] = false;
            basis[entering] = true;
        }
    }

    fn cut_values(&self, basis: &[bool], work: &mut usize) -> Result<Vec<i64>, Error> {
        let mut stack = vec![0];
        let mut visited = vec![false; self.balance.len()];
        let mut parent = vec![None; self.balance.len()];
        let mut order = Vec::with_capacity(self.balance.len());
        visited[0] = true;
        while let Some(node) = stack.pop() {
            order.push(node);
            charge(work, 1 + self.incidence[node].len())?;
            for &edge in &self.incidence[node] {
                if !basis[edge] || parent[node] == Some(edge) {
                    continue;
                }
                let peer = self.arcs[edge].other(node);
                if std::mem::replace(&mut visited[peer], true) {
                    return Err(Error::InvalidGraph);
                }
                parent[peer] = Some(edge);
                stack.push(peer);
            }
        }
        if order.len() != self.balance.len() {
            return Err(Error::InvalidGraph);
        }
        let mut balance = self.balance.clone();
        let mut cuts = vec![0; self.arcs.len()];
        for node in order.into_iter().skip(1).rev() {
            charge(work, 1)?;
            let edge = parent[node].ok_or(Error::InvalidGraph)?;
            let arc = self.arcs[edge];
            let amount = balance[node];
            cuts[edge] = if arc.from == node { amount } else { -amount };
            let peer = arc.other(node);
            balance[peer] = balance[peer]
                .checked_add(amount)
                .ok_or(Error::InvalidGraph)?;
        }
        Ok(cuts)
    }

    fn head_component(
        &self,
        basis: &[bool],
        leaving: usize,
        work: &mut usize,
    ) -> Result<Vec<bool>, Error> {
        let start = self.arcs[leaving].to;
        let mut stack = vec![start];
        let mut visited = vec![false; self.balance.len()];
        visited[start] = true;
        while let Some(node) = stack.pop() {
            charge(work, 1 + self.incidence[node].len())?;
            for &edge in &self.incidence[node] {
                if basis[edge] && edge != leaving {
                    let peer = self.arcs[edge].other(node);
                    if !std::mem::replace(&mut visited[peer], true) {
                        stack.push(peer);
                    }
                }
            }
        }
        Ok(visited)
    }

    fn certify(
        &self,
        levels: &[i64],
        basis: &[bool],
        cuts: &[i64],
        work: &mut usize,
    ) -> Result<i64, Error> {
        let mut balance = vec![0_i64; levels.len()];
        let mut primal = 0_i64;
        let mut dual = 0_i64;
        for (index, &arc) in self.arcs.iter().enumerate() {
            charge(work, 1)?;
            let slack = arc.slack(levels)?;
            let contribution = arc
                .weight
                .checked_mul(slack + 1)
                .ok_or(Error::InvalidGraph)?;
            primal = primal
                .checked_add(contribution)
                .ok_or(Error::InvalidGraph)?;
            if basis[index] {
                let flow = cuts[index];
                if flow < 0 || slack != 0 {
                    return Err(Error::InvalidGraph);
                }
                balance[arc.from] = balance[arc.from]
                    .checked_add(flow)
                    .ok_or(Error::InvalidGraph)?;
                balance[arc.to] = balance[arc.to]
                    .checked_sub(flow)
                    .ok_or(Error::InvalidGraph)?;
                dual = dual.checked_add(flow).ok_or(Error::InvalidGraph)?;
            }
        }
        if primal != dual || balance != self.balance {
            return Err(Error::InvalidGraph);
        }
        Ok(primal)
    }
}

fn shift(levels: &mut [i64], moved: &[bool], delta: i64, work: &mut usize) -> Result<(), Error> {
    charge(work, levels.len())?;
    for (level, &moved) in levels.iter_mut().zip(moved) {
        if moved {
            *level = level.checked_add(delta).ok_or(Error::InvalidGraph)?;
        }
    }
    Ok(())
}

fn charge(work: &mut usize, units: usize) -> Result<(), Error> {
    *work = work.checked_sub(units).ok_or(Error::WorkLimit)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unweighted(pairs: &[[usize; 2]]) -> Vec<WeightedEdge> {
        pairs
            .iter()
            .map(|&owners| WeightedEdge { owners, weight: 1 })
            .collect()
    }

    #[test]
    fn rank_dag_finds_optimal_ranks() {
        let edges = unweighted(&[[0, 1], [0, 2], [0, 4], [1, 3], [2, 3], [2, 4]]);
        assert_eq!(rank(&[1, 2, 3, 4, 5], &edges).unwrap().objective, 7);
    }

    #[test]
    fn rank_dag_improves_longest_path_through_simplex_exchange() {
        let edges = unweighted(&[[0, 3], [1, 2], [2, 3]]);
        assert_eq!(
            rank(&[1, 2, 3, 4], &edges).unwrap(),
            Ranking {
                objective: 3,
                levels: vec![1, 0, 1, 2]
            }
        );
    }

    #[test]
    fn rank_dag_uses_deterministic_normalized_optimum() {
        let edges = unweighted(&[[0, 1], [1, 2], [2, 3], [0, 4], [4, 3]]);
        let result = rank(&[1, 2, 3, 4, 5], &edges).unwrap();
        assert_eq!(result.levels, [0, 1, 2, 3, 1]);
        assert_eq!(result.objective, 6);
    }

    #[test]
    fn rank_dag_tie_uses_simplex_basis_without_secondary_postpass() {
        let edges = unweighted(&[[0, 1], [2, 3], [4, 0], [4, 3], [5, 1], [5, 2]]);
        let result = rank(&[1, 2, 3, 4, 5, 6], &edges).unwrap();
        assert_eq!(result.levels, [2, 3, 1, 2, 1, 0]);
        assert_eq!(result.objective, 8);
    }

    #[test]
    fn rank_dag_preserves_parallel_edge_rank_weight() {
        use super::super::{Interface, dag::prepare};
        use crate::Point;

        let ids = [1, 2, 3, 4, 5];
        let links = [[0, 1], [1, 2], [2, 3], [0, 4]]
            .into_iter()
            .chain(std::iter::repeat_n([4, 3], 10))
            .map(|owners| Interface {
                owners,
                offsets: [Point { x: 0.0, y: 0.0 }; 2],
                arrows: [false, true],
                label: None,
            })
            .collect::<Vec<_>>();
        let result = rank(&ids, &prepare(&ids, &links).unwrap()).unwrap();
        assert_eq!(result.objective, 15);
        assert_eq!(result.levels, [0, 1, 2, 3, 2]);
    }

    #[test]
    fn rank_dag_rejects_cycles() {
        let edges = unweighted(&[[0, 1], [1, 2], [2, 0]]);
        assert_eq!(rank(&[1, 2, 3], &edges), Err(Error::InvalidGraph));
    }
}
