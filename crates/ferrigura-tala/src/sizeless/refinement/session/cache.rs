// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/placement_cost.go and internal/placementcost/graph.go.

use std::cell::RefCell;
use std::collections::HashMap;

use super::{Geometry, StateHash, Work, geometry_bits};
use crate::{Error, NodeGeometry};

/// Placement scores belong to the owned refinement graph and survive each
/// local session. The option and routing cost bits are part of each key.
pub(in crate::sizeless::refinement) struct PlacementCostCache {
    incidence: Vec<Vec<i64>>,
    scores: RefCell<HashMap<u64, CachedCost>>,
}

#[derive(Clone, Copy)]
pub(in crate::sizeless::refinement) struct CachedCost {
    pub(in crate::sizeless::refinement) value: f64,
    pub(in crate::sizeless::refinement) units: u64,
}

pub(in crate::sizeless::refinement) struct PlacementCostSnapshot(HashMap<u64, CachedCost>);

impl PlacementCostCache {
    pub(in crate::sizeless::refinement) fn new(nodes: usize, edges: &[[usize; 2]]) -> Self {
        let mut incidence = vec![Vec::new(); nodes];
        for (edge, &[from, to]) in edges.iter().enumerate() {
            let id = i64::try_from(edge).expect("validated edge slot");
            incidence[from].push(id);
            if from != to {
                incidence[to].push(id);
            }
        }
        Self {
            incidence,
            scores: RefCell::default(),
        }
    }

    pub(in crate::sizeless::refinement) fn get(&self, hash: u64) -> Option<CachedCost> {
        self.scores.borrow().get(&hash).copied()
    }

    pub(in crate::sizeless::refinement) fn store(&self, hash: u64, value: f64, units: u64) {
        if hash != 0 {
            self.scores
                .borrow_mut()
                .insert(hash, CachedCost { value, units });
        }
    }

    pub(in crate::sizeless::refinement) fn snapshot(
        &self,
        work: &mut Work<'_>,
    ) -> Result<PlacementCostSnapshot, Error> {
        for _ in 0..self.entries() {
            work.add(1)?;
        }
        let snapshot = PlacementCostSnapshot(self.scores.borrow().clone());
        work.finish()?;
        Ok(snapshot)
    }

    pub(in crate::sizeless::refinement) fn restore(&self, snapshot: PlacementCostSnapshot) {
        self.scores.replace(snapshot.0);
    }

    pub(in crate::sizeless::refinement) fn entries(&self) -> usize {
        self.scores.borrow().len()
    }

    pub(in crate::sizeless::refinement) fn key(
        &self,
        header: StateHash,
        nodes: &[NodeGeometry],
    ) -> u64 {
        self.resume_key(header, 0, nodes.iter().map(geometry_bits))
    }

    pub(super) fn resume_key(
        &self,
        hash: StateHash,
        start: usize,
        geometry: impl Iterator<Item = Geometry>,
    ) -> u64 {
        geometry
            .enumerate()
            .fold(hash, |hash, (offset, bits)| {
                self.hash_node(hash, start + offset, bits)
            })
            .finish(std::iter::empty())
    }

    pub(super) fn update_prefix(
        &self,
        prefix: &mut Vec<StateHash>,
        start: usize,
        geometry: &[Geometry],
    ) {
        prefix.truncate(start + 1);
        let mut hash = prefix[start];
        for (offset, &bits) in geometry[start..].iter().enumerate() {
            hash = self.hash_node(hash, start + offset, bits);
            prefix.push(hash);
        }
    }

    fn hash_node(&self, hash: StateHash, node: usize, bits: Geometry) -> StateHash {
        hash.node(
            i64::try_from(node).expect("validated node slot"),
            Some(bits),
            self.incidence[node].iter().copied(),
        )
        .expect("refinement nodes are positioned")
    }
}
