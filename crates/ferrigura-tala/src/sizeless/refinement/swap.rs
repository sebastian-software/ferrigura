// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/{swap,transpose,stages,direct}.go.

use super::super::{
    direct_flat_component_for_trial, directed_mirror_axes, precision_compare, rotate_box_around,
};
use super::session::EdgeLengthSession;
use super::{Refinement, Work, compass};
use crate::layout_graph::OrientationTrial;
use crate::{Error, Graph, NodeGeometry, Point};

use super::{ClusterLink, ClusterRefinement, EdgeCost};

const SWAP_NEIGHBORHOOD: usize = 6;

struct SwapTrial {
    local: f64,
    global: f64,
    crossings: u32,
    positions: [Point; 2],
}

// Go synchronizes every active cluster in a successful swap transaction.
// A candidate can change member offsets even when its vessel stays in place.
pub(super) struct ClusterSwap {
    original: Vec<Option<ClusterLink>>,
    synchronized: Vec<Option<ClusterLink>>,
    geometry: Vec<ClusterRefinement>,
    committed: bool,
}

impl ClusterSwap {
    pub(super) fn new(
        clusters: &[ClusterRefinement],
        links: &[Option<ClusterLink>],
        nodes: &[NodeGeometry],
    ) -> Result<Self, Error> {
        let mut geometry = clusters.to_vec();
        let mut synchronized = links.to_vec();
        for cluster in &mut geometry {
            let vessel = nodes.get(cluster.vessel).ok_or(Error::InvalidGraph)?;
            cluster.synchronize_members(vessel.width, vessel.height, &mut synchronized)?;
        }
        Ok(Self {
            original: links.to_vec(),
            synchronized,
            geometry,
            committed: false,
        })
    }

    pub(super) fn update(
        self,
        geometry: &mut [ClusterRefinement],
        links: &mut [Option<ClusterLink>],
    ) {
        if self.committed {
            geometry.clone_from_slice(&self.geometry);
            links.copy_from_slice(&self.synchronized);
        }
    }

    fn prepare(&self, scorer: &mut EdgeCost) {
        if !self.committed {
            scorer.set_clusters(&self.synchronized);
        }
    }

    fn restore(&self, scorer: &mut EdgeCost) {
        if !self.committed {
            scorer.set_clusters(&self.original);
        }
    }

    fn commit(&mut self, scorer: &mut EdgeCost) {
        self.prepare(scorer);
        self.committed = true;
    }
}

impl Refinement<'_> {
    pub(super) fn swap_stuff(
        &mut self,
        graph: &Graph,
        work: &mut Work,
        orientation: &mut OrientationTrial,
        mut clusters: Option<&mut ClusterSwap>,
    ) -> Result<(), Error> {
        for _ in 0..4 {
            if !self.swap_nearby(work, clusters.as_deref_mut())? {
                break;
            }
        }
        let before = self.nodes.clone();
        if let Some(compound) = &self.compound {
            let edges = compound.graph.edges.iter().filter(|edge| {
                compound.graph.nodes[edge.from].parent.is_none()
                    || compound.graph.nodes[edge.to].parent.is_none()
            });
            let incident_edge_count = edges.clone().count();
            let directed = edges.filter_map(|edge| {
                (edge.source_arrow != edge.target_arrow).then_some([edge.from, edge.to])
            });
            let (mirror_x, mirror_y) = directed_mirror_axes(
                &self.nodes,
                directed,
                compass(compound.graph.direction),
                self.order.len(),
                incident_edge_count,
                orientation,
            );
            if !mirror_x && !mirror_y {
                return Ok(());
            }
            for body in &mut self.nodes {
                if mirror_x {
                    body.x = -body.x - body.width;
                }
                if mirror_y {
                    body.y = -body.y - body.height;
                }
            }
            self.mirror_frame_children();
            self.wrap_containers();
        } else {
            direct_flat_component_for_trial(graph, &mut self.nodes, orientation)?;
        }
        if self.nodes == before {
            return Ok(());
        }
        let after = self.nodes.clone();
        let result = self
            .validate_move(&before, self.order, work)
            .and_then(|valid| {
                if valid {
                    if let Some(clusters) = &clusters {
                        clusters.prepare(&mut self.scorer);
                    }
                    let score = self.score(work);
                    if let Some(clusters) = &clusters {
                        clusters.restore(&mut self.scorer);
                    }
                    score.map(Some)
                } else {
                    Ok(None)
                }
            });
        self.nodes = before;
        if let Some(score) = result?
            && !precision_compare(score, self.score(work)?).is_gt()
        {
            self.nodes = after;
            if let Some(clusters) = clusters {
                clusters.commit(&mut self.scorer);
            }
        }
        Ok(())
    }

    fn swap_nearby(
        &mut self,
        work: &mut Work,
        mut clusters: Option<&mut ClusterSwap>,
    ) -> Result<bool, Error> {
        let mut changed = false;
        let mut scores = EdgeLengthSession::new(self);
        for &node in self.order {
            if self.is_tree_member(node)
                || self.adjacency[node].is_empty()
                    && !self
                        .compound
                        .as_ref()
                        .is_some_and(|compound| compound.has_leaky_edge(node, &self.adjacency))
            {
                continue;
            }
            let baseline = self.local_swap_score(node, work)?;
            let global_baseline = scores.score_base(self, work)?;
            let crossing_baseline = scores.crossings(self, work)?;
            let candidates = self.swap_candidates(node);
            let before = self.nodes.clone();
            let mut best: Option<(usize, SwapTrial)> = None;
            for other in candidates {
                let pair = [node, other];
                let first = &before[node];
                let second = &before[other];
                let straight = [position(second), position(first)];
                let aligned = smart_swap(first, second);
                let regular = self.try_swap(
                    pair,
                    straight,
                    &before,
                    &mut scores,
                    work,
                    clusters.as_deref(),
                )?;
                let smart = self.try_swap(
                    pair,
                    aligned,
                    &before,
                    &mut scores,
                    work,
                    clusters.as_deref(),
                )?;
                let Some(candidate) = preferred_swap(regular, smart) else {
                    continue;
                };
                if candidate.crossings <= crossing_baseline
                    && (candidate.local == 0.0
                        || precision_compare(candidate.local, baseline).is_lt())
                    && precision_compare(candidate.global, global_baseline).is_lt()
                    && best.as_ref().is_none_or(|(_, prior)| {
                        precision_compare(candidate.global, prior.global).is_lt()
                    })
                {
                    best = Some((other, candidate));
                }
            }
            if let Some((other, trial)) = best {
                self.move_pair([node, other], trial.positions);
                self.wrap_containers();
                if let Some(clusters) = clusters.as_deref_mut() {
                    clusters.commit(&mut self.scorer);
                }
                changed = true;
            }
        }
        Ok(changed)
    }

    fn swap_candidates(&self, node: usize) -> Vec<usize> {
        let center = self.center(node);
        let siblings = self
            .compound
            .as_ref()
            .map_or(self.order, |compound| compound.siblings(node));
        let mut candidates = siblings
            .iter()
            .copied()
            .filter(|&other| other != node && !self.is_tree_member(other))
            .collect::<Vec<_>>();
        if candidates.len() <= SWAP_NEIGHBORHOOD {
            return candidates;
        }
        let distance = |other| {
            let p = self.center(other);
            let x = p.x - center.x;
            let y = p.y - center.y;
            x * x + y * y
        };
        candidates.sort_by(|&a, &b| distance(a).total_cmp(&distance(b)));
        candidates.truncate(SWAP_NEIGHBORHOOD);
        siblings
            .iter()
            .copied()
            .filter(|node| candidates.contains(node))
            .collect()
    }

    fn local_swap_score(&self, node: usize, work: &mut Work) -> Result<f64, Error> {
        let edge = self.scorer.score(node, &self.nodes, work)?;
        let symmetry = self.scorer.symmetry(node, &self.nodes, work)?;
        Ok(edge - self.scorer.global_symmetry_credit(node, symmetry))
    }

    fn try_swap(
        &mut self,
        pair: [usize; 2],
        positions: [Point; 2],
        before: &[NodeGeometry],
        scores: &mut EdgeLengthSession,
        work: &mut Work,
        clusters: Option<&ClusterSwap>,
    ) -> Result<Option<SwapTrial>, Error> {
        self.move_pair(pair, positions);
        self.wrap_containers();
        let result = self.validate_move(before, &pair, work).and_then(|valid| {
            if !valid {
                return Ok(None);
            }
            if let Some(clusters) = clusters {
                clusters.prepare(&mut self.scorer);
            }
            let result = (|| {
                Ok(Some(SwapTrial {
                    local: self.local_swap_score(pair[0], work)?,
                    global: scores.score_trial(self, work)?,
                    crossings: scores.crossings(self, work)?,
                    positions,
                }))
            })();
            if let Some(clusters) = clusters {
                clusters.restore(&mut self.scorer);
            }
            result
        });
        self.nodes.clone_from_slice(before);
        result
    }

    fn move_pair(&mut self, pair: [usize; 2], positions: [Point; 2]) {
        for (index, position) in pair.into_iter().zip(positions) {
            self.move_subtree(index, position);
        }
    }

    pub(super) fn transpose_all(&mut self, work: &mut Work) -> Result<(), Error> {
        for &node in self.order {
            let Some((pivot, moving)) = self.transpose_component(node, work)? else {
                continue;
            };
            let before = self.nodes.clone();
            let mut best_score = self.score(work)?;
            let mut best = None;
            for turns in 1..=3 {
                for &index in &moving {
                    let point =
                        rotate_box_around(&self.nodes[index], &self.nodes[pivot], turns, None);
                    self.move_subtree(index, point);
                }
                self.wrap_containers();
                let trial = self
                    .validate_move(&before, &moving, work)
                    .and_then(|valid| {
                        if !valid {
                            return Ok(None);
                        }
                        let score = self.score(work)?;
                        Ok(Some((score, self.nodes.clone())))
                    });
                self.nodes.clone_from(&before);
                if let Some((score, positions)) = trial?
                    && precision_compare(score, best_score).is_lt()
                {
                    best_score = score;
                    best = Some(positions);
                }
            }
            if let Some(positions) = best {
                self.nodes = positions;
            }
        }
        Ok(())
    }

    fn transpose_component(
        &self,
        node: usize,
        work: &mut Work,
    ) -> Result<Option<(usize, Vec<usize>)>, Error> {
        let Some(compound) = &self.compound else {
            return self
                .transpose_pivot(node, work)?
                .map(|pivot| {
                    self.component(node, &[pivot], work)
                        .map(|moving| (pivot, moving))
                })
                .transpose();
        };
        let neighbors = &self.adjacency[node];
        if !matches!(neighbors.len(), 1 | 2)
            || neighbors.iter().any(|&other| {
                compound.is_enclosing_pair(node, other)
                    || self
                        .orientation(node, other)
                        .is_some_and(|angle| angle.abs() % 2 == 1)
            })
        {
            return Ok(None);
        }
        let first = neighbors[0];
        let mut branch_parent = compound.shared_parent(node, first);
        let mut pivot = first;
        if let &[_, second] = neighbors.as_slice() {
            let second_parent = compound.shared_parent(node, second);
            let blocked = |owner| {
                let mut blocked = vec![node];
                blocked.extend(owner);
                blocked
            };
            let first_blocked = blocked(branch_parent);
            if self
                .transpose_reachable(first, &first_blocked, true, work)?
                .contains(&second)
            {
                return Ok(None);
            }
            let first_size = self
                .transpose_reachable(first, &first_blocked, false, work)?
                .len();
            let second_size = self
                .transpose_reachable(second, &blocked(second_parent), false, work)?
                .len();
            if first_size >= second_size {
                branch_parent = second_parent;
            } else {
                pivot = second;
            }
        }
        let moving =
            self.transpose_reachable(compound.branch(node, branch_parent), &[pivot], false, work)?;
        if moving
            .iter()
            .any(|&other| other == pivot || compound.ancestors[pivot].contains(&other))
        {
            return Ok(None);
        }
        Ok(Some((pivot, moving)))
    }

    fn transpose_pivot(&self, node: usize, work: &mut Work) -> Result<Option<usize>, Error> {
        if self.is_tree_member(node) || self.is_tree_sentinel(node) {
            return Ok(None);
        }
        let diagonal = |other| {
            self.orientation(node, other)
                .is_some_and(|angle| angle.abs() % 2 == 1)
        };
        match self.adjacency[node].as_slice() {
            [only] if !diagonal(*only) => Ok(Some(*only)),
            [a, b] if !diagonal(*a) && !diagonal(*b) => {
                let first = self.component(*a, &[node], work)?;
                if first.contains(b) {
                    return Ok(None);
                }
                let second = self.component(*b, &[node], work)?;
                Ok(Some(if first.len() >= second.len() { *a } else { *b }))
            }
            _ => Ok(None),
        }
    }
}

fn preferred_swap(regular: Option<SwapTrial>, smart: Option<SwapTrial>) -> Option<SwapTrial> {
    match (regular, smart) {
        (None, None) => None,
        (Some(trial), None) | (None, Some(trial)) => (trial.global != 0.0).then_some(trial),
        (Some(regular), Some(smart)) => {
            if regular.local == 0.0 && smart.local == 0.0 {
                if regular.global != 0.0 && smart.global == 0.0
                    || regular.global != 0.0
                        && precision_compare(regular.global, smart.global).is_lt()
                {
                    Some(regular)
                } else {
                    (smart.global != 0.0).then_some(smart)
                }
            } else if regular.local == 0.0
                || smart.local != 0.0 && precision_compare(smart.local, regular.local).is_lt()
            {
                Some(smart)
            } else {
                Some(regular)
            }
        }
    }
}

fn position(body: &NodeGeometry) -> Point {
    Point {
        x: body.x,
        y: body.y,
    }
}

fn smart_swap(a: &NodeGeometry, b: &NodeGeometry) -> [Point; 2] {
    let axis = |a: f64, a_size: f64, b: f64, b_size: f64| {
        if a + a_size < b {
            [b + b_size - a_size, a]
        } else if b + b_size < a {
            [b, a + a_size - b_size]
        } else {
            [a, b]
        }
    };
    let [ax, bx] = axis(a.x, a.width, b.x, b.width);
    let [ay, by] = axis(a.y, a.height, b.y, b.height);
    [Point { x: ax, y: ay }, Point { x: bx, y: by }]
}
