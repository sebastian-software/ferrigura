// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length.go.

use super::GraphArena;

const MAX_SCORING_ANCESTRY: usize = 4096;

#[derive(Default)]
pub(super) struct ScoringAncestry {
    chain: Vec<usize>,
    complete: bool,
}

impl ScoringAncestry {
    pub(super) fn reset_for_pool(&mut self) {
        self.chain.clear();
        self.complete = false;
    }

    pub(super) fn capture(&mut self, arena: &GraphArena, node: usize) {
        self.chain.clear();
        let mut current = Some(node);
        while let Some(node) = current {
            if self.chain.len() == MAX_SCORING_ANCESTRY {
                self.complete = false;
                return;
            }
            self.chain.push(node);
            current = arena.ancestry_parent(node);
        }
        self.complete = true;
    }

    pub(super) fn contains(&self, arena: &GraphArena, ancestor: Option<usize>) -> bool {
        ancestor.is_none_or(|ancestor| {
            if self.complete {
                self.chain.contains(&ancestor)
            } else {
                arena.is_descendant_of(self.chain[0], ancestor)
            }
        })
    }
}

#[cfg(test)]
mod tests;
