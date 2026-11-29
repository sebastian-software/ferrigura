// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_fanout.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{
    Cancellation, Cancelled, GraphArena, ScoringPoll, SourceEdgeLengthOptions,
    SourceSymmetryWorkspace, ViewId,
};

#[cfg(not(target_family = "wasm"))]
use crate::placement_cost::poll::edge_length_helper_count;
use crate::placement_cost::poll::{EDGE_LENGTH_WORKER_PANIC, edge_length_worker_count};

pub(super) fn available_processors() -> usize {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::sync::OnceLock;

        static PROCESSORS: OnceLock<usize> = OnceLock::new();
        *PROCESSORS
            .get_or_init(|| std::thread::available_parallelism().map_or(1, |count| count.get()))
    }
    #[cfg(target_family = "wasm")]
    {
        1
    }
}

pub(super) struct NodeTerms<'a> {
    arena: &'a GraphArena,
    nodes: &'a [usize],
    options: SourceEdgeLengthOptions<'a>,
    cell_size: f64,
    #[cfg(not(target_family = "wasm"))]
    edge_count: usize,
}

impl<'a> NodeTerms<'a> {
    pub(super) fn new(
        arena: &'a GraphArena,
        view: ViewId,
        options: SourceEdgeLengthOptions<'a>,
    ) -> Self {
        let graph = arena.view(view);
        Self {
            arena,
            nodes: &graph.nodes,
            options,
            cell_size: graph.cell_size,
            #[cfg(not(target_family = "wasm"))]
            edge_count: graph.edges.len(),
        }
    }

    pub(super) fn sum(
        &self,
        processors: usize,
        cancellation: Cancellation<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<f64, Cancelled> {
        #[cfg(not(target_family = "wasm"))]
        let helpers = edge_length_helper_count(self.nodes.len(), self.edge_count, processors);
        #[cfg(not(target_family = "wasm"))]
        if helpers != 0 && !matches!(cancellation, Cancellation::Poll(_)) {
            return self.sum_shared(helpers, cancellation);
        }
        let inline = || {
            let mut symmetry = symmetry_workspace(cancellation);
            let mut total = 0.0;
            for &node in self.nodes {
                total += self.term(node, cancellation, poll, &mut symmetry)?;
            }
            Ok(total)
        };
        // Custom error polls can inspect local state. The inline evaluator
        // retains their exact call order even on a multi-processor host.
        if edge_length_worker_count(self.nodes.len(), processors) <= 1 {
            return inline();
        }
        catch_unwind(AssertUnwindSafe(inline)).unwrap_or_else(|_| worker_invariant_failure())
    }

    fn term(
        &self,
        node: usize,
        cancellation: Cancellation<'_>,
        poll: &ScoringPoll<'_>,
        symmetry: &mut SourceSymmetryWorkspace,
    ) -> Result<f64, Cancelled> {
        let mut value = self
            .arena
            .source_node_edge_length(node, self.options, cancellation)?;
        if self.options.include_node_sizes {
            let columns = self.arena.source_column_crossing_cost(
                node,
                self.options.abductions,
                cancellation,
            )?;
            let symmetry = self.arena.source_node_symmetry_polled(
                node,
                self.options.abductions,
                true,
                poll,
                symmetry,
            )?;
            value =
                self.arena
                    .source_placement_term(node, value + columns, symmetry, self.cell_size);
        }
        poll.check()?;
        Ok(value)
    }
}

fn symmetry_workspace(cancellation: Cancellation<'_>) -> SourceSymmetryWorkspace {
    SourceSymmetryWorkspace::new(matches!(cancellation, Cancellation::Signal(_)))
}

fn worker_invariant_failure() -> ! {
    resume_unwind(Box::new(EDGE_LENGTH_WORKER_PANIC))
}

#[cfg(not(target_family = "wasm"))]
mod workers;
