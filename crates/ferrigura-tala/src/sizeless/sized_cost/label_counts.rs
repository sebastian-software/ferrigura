// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length.go.

use std::collections::HashMap;

use super::IncidentEdge;

#[cfg(test)]
mod tests;

const MAX_LINEAR_LABELED_EDGES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum EndpointId {
    Slot(usize),
    Entity(i64),
}

type Pair = [EndpointId; 2];

#[derive(Default)]
pub(super) struct LabeledPairs {
    labeled: Vec<(usize, Pair)>,
    counts: HashMap<Pair, u32>,
}

impl LabeledPairs {
    pub(super) fn recount(
        &mut self,
        incident: &mut [IncidentEdge],
        endpoints: impl Fn(usize, IncidentEdge) -> Pair,
    ) {
        self.labeled.clear();
        self.counts.clear();
        for (slot, edge) in incident.iter_mut().enumerate() {
            edge.paired_labels = 0;
            if edge.labeled {
                self.labeled.push((slot, endpoints(slot, *edge)));
            }
        }
        if self.labeled.len() > MAX_LINEAR_LABELED_EDGES {
            for &(_, pair) in &self.labeled {
                *self.counts.entry(pair).or_default() += 1;
            }
            for &(slot, pair) in &self.labeled {
                incident[slot].paired_labels = self.counts[&pair];
            }
        } else {
            for &(slot, pair) in &self.labeled {
                let count = self
                    .labeled
                    .iter()
                    .filter(|&&(_, other)| other == pair)
                    .count();
                incident[slot].paired_labels =
                    u32::try_from(count).expect("at most 64 labeled edges in a linear scan");
            }
        }
    }
}
