// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/edge_abduction_scratch.go.

use std::{cell::Cell, thread::LocalKey};

use crate::layout_graph::scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease};

pub(super) struct EdgeAbductionFlags(pub(super) Vec<bool>);

thread_local! {
    static POOL: Cell<Option<EdgeAbductionFlags>> = const { Cell::new(None) };
}

impl Default for EdgeAbductionFlags {
    fn default() -> Self {
        Self(Vec::with_capacity(16))
    }
}

impl Scratch for EdgeAbductionFlags {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &POOL
    }

    fn reset_for_pool(&mut self) -> bool {
        if self.0.capacity() > MAX_RETAINED_ENTRIES {
            return false;
        }
        self.0.clear();
        true
    }
}

impl EdgeAbductionFlags {
    pub(super) fn borrow(length: usize) -> ScratchLease<Self> {
        let mut scratch = ScratchLease::<Self>::new();
        scratch.0.resize(length, false);
        scratch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Error,
        layout_graph::source_views::{SourceEdgeAbduction, tests::arena},
        limits::OptimizationWorkGuard,
    };

    #[test]
    fn source_edge_abduction_flags_refuse_oversized_retention() {
        let mut oversized = EdgeAbductionFlags::borrow(MAX_RETAINED_ENTRIES + 1);
        oversized.0.fill(true);
        assert!(oversized.0.capacity() > MAX_RETAINED_ENTRIES);
        println!("TALA_SOURCE_ABDUCTION_POOL request {}", oversized.0.len());
        drop(oversized);
        let checked_out: [_; 4] = std::array::from_fn(|_| EdgeAbductionFlags::borrow(0));
        for scratch in checked_out {
            assert!(scratch.0.capacity() <= MAX_RETAINED_ENTRIES);
            println!("TALA_SOURCE_ABDUCTION_POOL retained-oversized false");
        }
    }

    #[test]
    fn source_optimizer_clears_reused_abduction_flags_after_success_and_budget_failure() {
        let graph = arena(4, &[[0, 1], [0, 1]]);
        let abductions = [2, 3].map(|original| SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: 0,
            original_from: None,
            original_to: Some(original),
            current_from: Some(0),
            current_to: Some(1),
        });
        let mut adjacent = Vec::new();
        for limit in [5, 4, 5] {
            let mut work = OptimizationWorkGuard::uncancellable("LocalOptimize", limit);
            let result = graph
                .optimizer_adjacents(0, &abductions, &mut adjacent, &mut work)
                .map_err(|error| error.into_layout_error());
            assert_eq!(work.used(), limit);
            if limit == 5 {
                assert_eq!(result, Ok(()));
                assert_eq!(adjacent, [2, 3]);
                println!(
                    "TALA_SOURCE_ABDUCTION_POOL adjacent {} ok {} {}",
                    work.used(),
                    graph.ordered_graph.nodes[adjacent[0]].id,
                    graph.ordered_graph.nodes[adjacent[1]].id,
                );
            } else {
                assert_eq!(result, Err(Error::WorkLimit));
                println!("TALA_SOURCE_ABDUCTION_POOL adjacent {} budget", work.used());
            }
        }
    }
}
