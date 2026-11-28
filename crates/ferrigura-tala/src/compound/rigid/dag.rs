// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/hierarchy/discovery.go.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use serde::Serialize;

use super::Interface;
use crate::Error;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WeightedEdge {
    pub(crate) owners: [usize; 2],
    pub(crate) weight: usize,
}

pub(super) fn prepare(ids: &[i64], interfaces: &[Interface]) -> Result<Vec<WeightedEdge>, Error> {
    prepare_edges(
        ids,
        interfaces
            .iter()
            .map(|interface| (interface.owners, interface.arrows)),
    )
}

pub(crate) fn prepare_edges(
    ids: &[i64],
    links: impl IntoIterator<Item = ([usize; 2], [bool; 2])>,
) -> Result<Vec<WeightedEdge>, Error> {
    let mut directed = Vec::new();
    let mut neutral = Vec::new();
    for (owners, arrows) in links {
        match arrows {
            [true, false] => directed.push([owners[1], owners[0]]),
            [false, true] => directed.push(owners),
            _ => neutral.push(owners),
        }
    }
    let reversed = feedback(ids, &directed);
    for (link, reverse) in directed.iter_mut().zip(reversed) {
        if reverse {
            link.swap(0, 1);
        }
    }
    if !neutral.is_empty() {
        let order = topological_order(ids, &directed)?;
        let mut rank = vec![0; ids.len()];
        for (index, node) in order.into_iter().enumerate() {
            rank[node] = index;
        }
        directed.extend(neutral.into_iter().map(|mut link| {
            if rank[link[0]] > rank[link[1]] {
                link.swap(0, 1);
            }
            link
        }));
    }
    let mut weights = BTreeMap::new();
    for owners @ [from, to] in directed {
        let (_, weight) = weights
            .entry([ids[from], ids[to]])
            .or_insert((owners, 0_usize));
        *weight += 1;
    }
    Ok(weights
        .into_values()
        .map(|(owners, weight)| WeightedEdge { owners, weight })
        .collect())
}

fn topological_order(ids: &[i64], directed: &[[usize; 2]]) -> Result<Vec<usize>, Error> {
    let mut indegrees = vec![0; ids.len()];
    let mut next = vec![Vec::new(); ids.len()];
    for &[from, to] in directed {
        indegrees[to] += 1;
        next[from].push(to);
    }
    let mut ready: BinaryHeap<_> = indegrees
        .iter()
        .enumerate()
        .filter_map(|(node, &count)| (count == 0).then_some(Reverse((ids[node], node))))
        .collect();
    let mut order = Vec::with_capacity(ids.len());
    while let Some(Reverse((_, node))) = ready.pop() {
        order.push(node);
        for &peer in &next[node] {
            indegrees[peer] -= 1;
            if indegrees[peer] == 0 {
                ready.push(Reverse((ids[peer], peer)));
            }
        }
    }
    if order.len() != ids.len() {
        return Err(Error::InvalidGraph);
    }
    Ok(order)
}

fn feedback(ids: &[i64], directed: &[[usize; 2]]) -> Vec<bool> {
    let mut outgoing = vec![Vec::new(); ids.len()];
    let mut incoming = vec![Vec::new(); ids.len()];
    for &[from, to] in directed {
        outgoing[from].push(to);
        incoming[to].push(from);
    }
    let mut visited = vec![false; ids.len()];
    let mut finished = Vec::with_capacity(ids.len());
    for node in 0..ids.len() {
        finish_component(node, &outgoing, &mut visited, &mut finished);
    }
    let mut group = vec![usize::MAX; ids.len()];
    let mut edges_by_group: Vec<Vec<usize>> = Vec::new();
    for node in finished.into_iter().rev() {
        if group[node] != usize::MAX {
            continue;
        }
        let index = edges_by_group.len();
        edges_by_group.push(Vec::new());
        let mut queue = vec![node];
        group[node] = index;
        let mut head = 0;
        while let Some(&current) = queue.get(head) {
            head += 1;
            for &peer in &incoming[current] {
                if group[peer] == usize::MAX {
                    group[peer] = index;
                    queue.push(peer);
                }
            }
        }
    }
    for (edge, &[from, to]) in directed.iter().enumerate() {
        if group[from] == group[to] {
            edges_by_group[group[from]].push(edge);
        }
    }
    let mut reverse = vec![false; directed.len()];
    for edges in edges_by_group.iter().filter(|edges| !edges.is_empty()) {
        mark_component_feedback(ids, directed, edges, &mut reverse);
    }
    reverse
}

// The rigid proxy admits at most 64 root blocks, which also bounds DFS depth.
fn finish_component(
    node: usize,
    outgoing: &[Vec<usize>],
    visited: &mut [bool],
    finished: &mut Vec<usize>,
) {
    if std::mem::replace(&mut visited[node], true) {
        return;
    }
    for &peer in &outgoing[node] {
        finish_component(peer, outgoing, visited, finished);
    }
    finished.push(node);
}

fn mark_component_feedback(
    ids: &[i64],
    directed: &[[usize; 2]],
    edges: &[usize],
    reverse: &mut [bool],
) {
    let mut outgoing = vec![Vec::new(); ids.len()];
    let mut incoming = vec![Vec::new(); ids.len()];
    let mut indegree = vec![0_usize; ids.len()];
    let mut outdegree = vec![0_usize; ids.len()];
    for &edge in edges {
        let [from, to] = directed[edge];
        outgoing[from].push(edge);
        incoming[to].push(edge);
        outdegree[from] += 1;
        indegree[to] += 1;
    }
    let mut retained = vec![true; ids.len()];
    let mut order: Vec<_> = (0..ids.len()).collect();
    order.sort_unstable_by_key(|&node| ids[node]);
    loop {
        for prune_sinks in [true, false] {
            while let Some(node) = order.iter().copied().find(|&node| {
                retained[node]
                    && if prune_sinks {
                        outdegree[node]
                    } else {
                        indegree[node]
                    } == 0
            }) {
                prune(
                    node,
                    directed,
                    &incoming,
                    &outgoing,
                    &mut retained,
                    &mut indegree,
                    &mut outdegree,
                );
            }
        }
        let Some(max) = order
            .iter()
            .copied()
            .filter(|&node| retained[node])
            .max_by_key(|&node| {
                (
                    isize::try_from(outdegree[node]).unwrap()
                        - isize::try_from(indegree[node]).unwrap(),
                    outdegree[node] + indegree[node],
                    Reverse(ids[node]),
                )
            })
        else {
            break;
        };
        for &edge in &incoming[max] {
            if retained[directed[edge][0]] {
                reverse[edge] = true;
            }
        }
        prune(
            max,
            directed,
            &incoming,
            &outgoing,
            &mut retained,
            &mut indegree,
            &mut outdegree,
        );
    }
}

fn prune(
    node: usize,
    edges: &[[usize; 2]],
    incoming: &[Vec<usize>],
    outgoing: &[Vec<usize>],
    retained: &mut [bool],
    indegree: &mut [usize],
    outdegree: &mut [usize],
) {
    retained[node] = false;
    for &edge in &incoming[node] {
        let peer = edges[edge][0];
        if retained[peer] {
            outdegree[peer] -= 1;
        }
    }
    for &edge in &outgoing[node] {
        let peer = edges[edge][1];
        if retained[peer] {
            indegree[peer] -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;

    fn edges(pairs: &[[usize; 2]]) -> Vec<Interface> {
        pairs
            .iter()
            .map(|&owners| Interface {
                owners,
                offsets: [Point { x: 0.0, y: 0.0 }; 2],
                arrows: [false, true],
                label: None,
            })
            .collect()
    }

    #[test]
    fn make_simple_dag_preserves_sources_and_sinks() {
        let links = edges(&[[0, 1], [1, 2]]);
        for _ in 0..2 {
            let prepared = prepare(&[1, 2, 3], &links).unwrap();
            assert_eq!(
                prepared,
                [
                    WeightedEdge {
                        owners: [0, 1],
                        weight: 1
                    },
                    WeightedEdge {
                        owners: [1, 2],
                        weight: 1
                    },
                ],
            );
        }
    }

    #[test]
    fn directed_cycle_feedback_stays_inside_strong_components() {
        let directed = [[0, 1], [1, 0], [2, 3], [3, 2], [2, 3], [2, 3], [0, 2]];
        assert_eq!(
            feedback(&[1, 2, 3, 4], &directed),
            [false, true, false, true, false, false, false],
        );
        let prepared = prepare(&[1, 2, 3, 4], &edges(&directed)).unwrap();
        assert_eq!(
            prepared,
            [
                WeightedEdge {
                    owners: [0, 1],
                    weight: 2
                },
                WeightedEdge {
                    owners: [0, 2],
                    weight: 1
                },
                WeightedEdge {
                    owners: [2, 3],
                    weight: 4
                },
            ]
        );
    }

    #[test]
    fn neutral_edges_follow_stable_directed_precedence() {
        let mut links = edges(&[[0, 1], [0, 2], [3, 0], [1, 2], [1, 3]]);
        for arrows in [[true; 2], [false; 2]] {
            links[3].arrows = arrows;
            links[4].arrows = arrows;
            let baseline = prepare(&[1, 2, 3, 4], &links).unwrap();
            let mut reversed = links.clone();
            reversed[3].owners.swap(0, 1);
            reversed[4].owners.swap(0, 1);
            reversed.reverse();
            assert_eq!(prepare(&[1, 2, 3, 4], &reversed).unwrap(), baseline);
            assert_eq!(
                baseline.iter().map(|edge| edge.owners).collect::<Vec<_>>(),
                [[0, 1], [0, 2], [1, 2], [3, 0], [3, 1]]
            );
        }
    }
}
