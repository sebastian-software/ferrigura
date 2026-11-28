// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/placement_cost.go and internal/placementcost/graph.go.

use std::cell::RefCell;
use std::collections::HashMap;

use super::{Geometry, StateHash, geometry_bits};
use crate::NodeGeometry;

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

    pub(in crate::sizeless::refinement) fn key(
        &self,
        header: StateHash,
        nodes: &[NodeGeometry],
    ) -> u64 {
        self.key_from_bits(header, nodes.iter().map(geometry_bits))
    }

    pub(super) fn key_from_bits(
        &self,
        mut hash: StateHash,
        geometry: impl Iterator<Item = Geometry>,
    ) -> u64 {
        for (node, (bits, edges)) in geometry.zip(&self.incidence).enumerate() {
            hash = hash
                .node(
                    i64::try_from(node).expect("validated node slot"),
                    Some(bits),
                    edges.iter().copied(),
                )
                .expect("refinement nodes are positioned");
        }
        hash.finish(std::iter::empty())
    }
}
