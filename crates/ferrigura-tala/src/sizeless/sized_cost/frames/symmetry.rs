// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placementcost/symmetry.go.

use std::collections::HashSet;

use super::FrameCosts;
use crate::sizeless::Work;
use crate::sizeless::sized_cost::obstruction::ObstructionBounds;
use crate::sizeless::sized_cost::symmetry::{mirrored_across_x, overlaps_y};
use crate::{Error, NodeGeometry};

const MAX_NEIGHBOR_DISTANCE: f64 = 1200.0;

impl FrameCosts {
    pub(in crate::sizeless::sized_cost) fn symmetry(
        &self,
        frame: usize,
        positions: &[NodeGeometry],
        cell: f64,
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.symmetry_at(self.frame_ids[frame], positions, cell, true, work)
    }

    fn symmetry_at(
        &self,
        node: i64,
        positions: &[NodeGeometry],
        cell: f64,
        check_neighbors: bool,
        work: &mut Work,
    ) -> Result<f64, Error> {
        let topology = &self.topology;
        let center = topology.nodes[&node].1.bounds(positions);
        let mut score = 0.0;
        let mut count = 0;
        let mut used = vec![false; self.abductions.len()];
        let mut seen = HashSet::new();
        let mut neighbors = Vec::new();
        let is_container = topology.children.contains_key(&Some(node));
        if is_container && self.restored {
            for child in &topology.children[&Some(node)] {
                let protrudes = self.adjacency[child].iter().any(|peer| {
                    topology.nodes[peer]
                        .0
                        .is_none_or(|parent| !self.ancestry[&parent].contains(&node))
                });
                if protrudes && seen.insert(*child) {
                    score += self.symmetry_at(*child, positions, cell, check_neighbors, work)?;
                    count += 1;
                }
            }
        } else if is_container {
            for (used, edge) in used.iter_mut().zip(&self.abductions) {
                work.add(1)?;
                let mut from = None;
                let mut to = None;
                if edge.current[0] == node {
                    from = edge.original[0];
                }
                if edge.current[1] == node {
                    to = edge.original[1];
                }
                for neighbor in [from, to].into_iter().flatten() {
                    *used = true;
                    if seen.insert(neighbor) {
                        score +=
                            self.symmetry_at(neighbor, positions, cell, check_neighbors, work)?;
                        count += 1;
                    }
                }
            }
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
            if seen.insert(peer) {
                neighbors.push(peer);
            }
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
            if let Some(peer) = peer
                && seen.insert(peer)
            {
                neighbors.push(peer);
            }
        }
        neighbors.retain(|id| {
            center.distance_to(topology.nodes[id].1.bounds(positions)) <= MAX_NEIGHBOR_DISTANCE
        });
        count += neighbors.len();

        let parent = topology.nodes[&node].0;
        let mut matched = vec![false; neighbors.len()];
        for (slot, &first) in neighbors.iter().enumerate() {
            if matched[slot] {
                continue;
            }
            let (first_parent, first_body) = topology.nodes[&first];
            let a = first_body.bounds(positions);
            let mut best = None;
            let mut best_score = 0.0;
            for (other, &second) in neighbors.iter().enumerate().skip(slot + 1) {
                work.add(1)?;
                let (second_parent, second_body) = topology.nodes[&second];
                if matched[other] || first_parent != second_parent {
                    continue;
                }
                let b = second_body.bounds(positions);
                let a_area = a.width() * a.height();
                let b_area = b.width() * b.height();
                if a_area > 2.0 * b_area || b_area > 2.0 * a_area {
                    continue;
                }
                let aligned = if mirrored_across_x(center, a, b, cell) {
                    overlaps_y(center, a) && overlaps_y(center, b)
                } else if mirrored_across_x(
                    center.transposed(),
                    a.transposed(),
                    b.transposed(),
                    cell,
                ) {
                    overlaps_y(center.transposed(), a.transposed())
                        && overlaps_y(center.transposed(), b.transposed())
                } else {
                    continue;
                };
                let envelope = ObstructionBounds::new(Some(center))
                    .including(ObstructionBounds::new(Some(a)))
                    .including(ObstructionBounds::new(Some(b)));
                let candidates = topology.children[&parent].iter().chain(
                    (first_parent != parent)
                        .then(|| &topology.children[&first_parent])
                        .into_iter()
                        .flatten(),
                );
                let mut blocked = false;
                for &obstacle in candidates {
                    work.add(1)?;
                    let body = topology.nodes[&obstacle].1.bounds(positions);
                    if envelope.excludes(Some(body))
                        || [node, first, second].iter().any(|&id| {
                            self.ancestry[&id].contains(&obstacle)
                                || self.ancestry[&obstacle].contains(&id)
                        })
                    {
                        continue;
                    }
                    if body.blocks(center.center(), a.center())
                        || body.blocks(center.center(), b.center())
                    {
                        blocked = true;
                        break;
                    }
                }
                let value = if aligned { 2.0 } else { 0.5 };
                if !blocked && value > best_score {
                    best = Some(other);
                    best_score = value;
                    if aligned {
                        break;
                    }
                }
            }
            if let Some(other) = best {
                matched[slot] = true;
                matched[other] = true;
                score += best_score;
            }
        }
        if check_neighbors {
            for (&neighbor, matched) in neighbors.iter().zip(matched) {
                if !matched {
                    score += self.symmetry_at(neighbor, positions, cell, false, work)?;
                }
            }
        }
        if count == 0 {
            return Ok(0.0);
        }
        Ok(score / f64::from(u32::try_from(count).map_err(|_| Error::WorkLimit)?))
    }
}
