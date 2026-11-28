// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placementcost/symmetry.go.

use std::collections::HashSet;

use super::FrameCosts;
use crate::sizeless::Work;
use crate::sizeless::sized_cost::symmetry::{PairScan, SymmetryBody, SymmetryRays, symmetry_pairs};
use crate::{Error, NodeGeometry, Point};

const MAX_NEIGHBOR_DISTANCE: f64 = 1200.0;
const MEMBERSHIP_SET_THRESHOLD: usize = 32;

#[cfg(test)]
mod tests;

struct SymmetryMembers {
    children: Vec<i64>,
    adjacent: Vec<i64>,
    set: Option<HashSet<i64>>,
    threshold: usize,
}

enum Member {
    Child,
    Adjacent,
}

impl SymmetryMembers {
    fn new(threshold: usize) -> Self {
        Self {
            children: Vec::new(),
            adjacent: Vec::new(),
            set: None,
            threshold,
        }
    }

    fn add(&mut self, node: i64, kind: Member) -> bool {
        let present = self.set.as_ref().map_or_else(
            || self.children.contains(&node) || self.adjacent.contains(&node),
            |set| set.contains(&node),
        );
        if present {
            return false;
        }
        match kind {
            Member::Child => self.children.push(node),
            Member::Adjacent => self.adjacent.push(node),
        };
        if let Some(set) = &mut self.set {
            set.insert(node);
        } else if self.children.len() + self.adjacent.len() > self.threshold {
            self.set = Some(
                self.children
                    .iter()
                    .chain(&self.adjacent)
                    .copied()
                    .collect(),
            );
        }
        true
    }
}

impl FrameCosts {
    pub(in crate::sizeless::sized_cost) fn symmetry(
        &self,
        frame: usize,
        positions: &[NodeGeometry],
        cell: f64,
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.symmetry_at(
            self.frame_ids[frame],
            positions,
            cell,
            true,
            MEMBERSHIP_SET_THRESHOLD,
            work,
        )
    }

    fn symmetry_at(
        &self,
        node: i64,
        positions: &[NodeGeometry],
        cell: f64,
        check_neighbors: bool,
        set_threshold: usize,
        work: &mut Work,
    ) -> Result<f64, Error> {
        let topology = &self.topology;
        let center = topology.nodes[&node].1.bounds(positions);
        let mut score = 0.0;
        let mut used = vec![false; self.abductions.len()];
        let mut members = SymmetryMembers::new(set_threshold);
        let is_container = topology.children.contains_key(&Some(node));
        if is_container && self.restored {
            for child in &topology.children[&Some(node)] {
                let protrudes = self.adjacency[child].iter().any(|peer| {
                    topology.nodes[peer]
                        .0
                        .is_none_or(|parent| !self.ancestry[&parent].contains(&node))
                });
                if protrudes {
                    members.add(*child, Member::Child);
                }
            }
        } else if is_container {
            for (used, edge) in used.iter_mut().zip(&self.abductions) {
                work.add(1)?;
                for side in [0, 1] {
                    if edge.current[side] == node
                        && let Some(neighbor) = edge.original[side]
                    {
                        *used = true;
                        if !members.add(neighbor, Member::Child) {
                            break;
                        }
                    }
                }
            }
        }
        for &child in &members.children {
            score +=
                self.symmetry_at(child, positions, cell, check_neighbors, set_threshold, work)?;
        }
        for &adjacent in &self.adjacency[&node] {
            let mut peer = adjacent;
            let mut connected_to_child = false;
            if is_container {
                for (used, edge) in used.iter_mut().zip(&self.abductions) {
                    work.add(1)?;
                    if edge.current == [node, adjacent] && edge.original[0].is_some() {
                        connected_to_child = true;
                        break;
                    }
                    if edge.current == [adjacent, node] {
                        *used = true;
                        if edge.original[1].is_some() {
                            connected_to_child = true;
                            break;
                        }
                    }
                }
            }
            if connected_to_child {
                continue;
            }
            for (used, edge) in used.iter_mut().zip(&self.abductions) {
                work.add(1)?;
                if *used {
                    continue;
                }
                if edge.current == [node, adjacent] {
                    *used = true;
                    peer = edge.original[1].unwrap_or(adjacent);
                    break;
                }
                if edge.current == [adjacent, node] {
                    *used = true;
                    peer = edge.original[0].unwrap_or(adjacent);
                    break;
                }
            }
            members.add(peer, Member::Adjacent);
        }
        for edge in &self.abductions {
            work.add(1)?;
            let mut peer = None;
            if edge.original[0] == Some(node) {
                peer = Some(edge.original[1].unwrap_or(edge.current[1]));
            }
            if edge.original[1] == Some(node) {
                peer = Some(edge.original[0].unwrap_or(edge.current[0]));
            }
            if let Some(peer) = peer {
                members.add(peer, Member::Adjacent);
            }
        }
        let mut neighbors = members.adjacent;
        neighbors.retain(|id| {
            center.distance_to(topology.nodes[id].1.bounds(positions)) <= MAX_NEIGHBOR_DISTANCE
        });
        let count = members.children.len() + neighbors.len();

        let mut matched = vec![false; neighbors.len()];
        let scan = PairScan::new(cell);
        score += symmetry_pairs(
            node,
            &neighbors,
            &mut matched,
            scan,
            |id| {
                let (parent, body) = topology.nodes[&id];
                let root = &positions[body.frame];
                let (width, height) = body
                    .relative
                    .map_or((root.width, root.height), |r| (r.width, r.height));
                let bounds = body.bounds(positions);
                SymmetryBody::new(
                    parent,
                    Point {
                        x: bounds.left,
                        y: bounds.top,
                    },
                    width,
                    height,
                )
            },
            work,
            |ids, bodies, work| {
                let rays = SymmetryRays::new(bodies);
                let parent = bodies[0].parent;
                let other_parent = bodies[1].parent;
                let own = &topology.children[&parent];
                let other = if other_parent == parent {
                    &[]
                } else {
                    topology.children[&other_parent].as_slice()
                };
                rays.obstructed(
                    [own, other],
                    |obstacle| {
                        work.add(1)?;
                        Ok(Some(topology.nodes[&obstacle].1.bounds(positions)))
                    },
                    |obstacle| {
                        !ids.iter().any(|&id| {
                            self.ancestry[&id].contains(&obstacle)
                                || self.ancestry[&obstacle].contains(&id)
                        })
                    },
                    || scan.check(),
                )
            },
        )?;
        if check_neighbors {
            for (&neighbor, matched) in neighbors.iter().zip(matched) {
                if !matched {
                    score +=
                        self.symmetry_at(neighbor, positions, cell, false, set_threshold, work)?;
                }
            }
        }
        if count == 0 {
            return Ok(0.0);
        }
        Ok(score / f64::from(u32::try_from(count).map_err(|_| Error::WorkLimit)?))
    }
}
