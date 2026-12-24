// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{layout,preprocess_helpers,types}.go.

use std::collections::{HashMap, HashSet};

use super::LayoutEdge;
use super::source_views::{GraphArena, SnapshotError, TreeId, TreeView, ViewId};
use crate::Error;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum EdgeDirection {
    Outwards,
    Inwards,
    Bidirectional,
    Undirected,
}

pub(super) fn edge_direction(node: usize, edge: &LayoutEdge) -> EdgeDirection {
    match (edge.source_arrow, edge.target_arrow) {
        (true, true) => EdgeDirection::Bidirectional,
        (false, false) => EdgeDirection::Undirected,
        _ if edge.to == node => EdgeDirection::Inwards,
        _ => EdgeDirection::Outwards,
    }
}

mod extraction;
mod forest;
#[allow(
    dead_code,
    reason = "PlaceTrees geometry and transaction trials are ported separately"
)]
mod placement;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use proof::fixture as source_fixture;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{TreePreprocessCapture, TreePreprocessInput, tree_preprocess_checkpoint};
mod topology;
#[cfg(any(test, feature = "oracle-probes"))]
mod transaction_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use transaction_proof::{
    TreeTransactionCapture, TreeTransactionInput, tree_transaction_checkpoint,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
struct TreeMaps {
    roots: crate::fast_hash::FastHashMap<usize, Vec<TreeId>>,
    arrowheads: HashMap<usize, HashSet<String>>,
}

struct Preprocessing<'a, 'w, 'c> {
    arena: &'a mut GraphArena,
    view: ViewId,
    work: &'w mut WorkGuard<'c>,
}

const STAGE: &str = "PreprocessTrees";

struct TreeStageError(Error);

impl From<SnapshotError> for TreeStageError {
    fn from(error: SnapshotError) -> Self {
        Self(error.into_layout_error())
    }
}

/// Prepares the current candidate view using the source validation and
/// topology transaction boundaries.
pub(crate) fn preprocess_trees(
    arena: &mut GraphArena,
    view: ViewId,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    preprocess_trees_with_work_limit(arena, view, cancellation, MAX_ENGINE_WORK_UNITS)
}

fn preprocess_trees_with_work_limit(
    arena: &mut GraphArena,
    view: ViewId,
    cancellation: Cancellation<'_>,
    limit: i64,
) -> Result<(), Error> {
    arena
        .validate_source_view(view, cancellation, STAGE)
        .map_err(|error| error.into_layout_error())?;
    let mut work =
        WorkGuard::new(cancellation, STAGE, limit).map_err(WorkError::into_layout_error)?;
    arena
        .topology_transaction(view, &mut work, |arena, work| {
            preprocess_trees_guarded(arena, view, work).map_err(TreeStageError)
        })
        .map_err(|error| error.0)
}

/// Executes the guarded body of Go Preprocess after graph validation and
/// topology snapshot acquisition. Its caller owns the rollback transaction.
pub(crate) fn preprocess_trees_guarded(
    arena: &mut GraphArena,
    view: ViewId,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut state = Preprocessing { arena, view, work };
    let trees = state.extract_trees()?;
    state.arena.replace_trees(view, trees);
    state.step()?;
    state.check()?;
    state.put_back_non_branching_trees()?;
    state.build_node_to_tree()?;
    state.check()
}

impl Preprocessing<'_, '_, '_> {
    fn step(&mut self) -> Result<(), Error> {
        self.work.step().map_err(WorkError::into_layout_error)
    }

    fn check(&self) -> Result<(), Error> {
        self.work.check().map_err(WorkError::into_layout_error)
    }

    fn create_tree(&mut self, node: usize) -> TreeId {
        let id = TreeId(self.arena.tree_records.len());
        self.arena.tree_records.push(TreeView {
            node,
            parent: None,
            children: Default::default(),
            sentinel_edge: None,
            orientation: None,
        });
        id
    }

    fn tree(&self, id: TreeId) -> &TreeView {
        &self.arena.tree_records[id.0]
    }

    fn tree_mut(&mut self, id: TreeId) -> &mut TreeView {
        &mut self.arena.tree_records[id.0]
    }

    fn children(&self, parent: Option<usize>) -> &[usize] {
        self.arena
            .containers(self.view)
            .get(&parent)
            .map_or(&[], Vec::as_slice)
    }

    fn direction(&self, tree: TreeId) -> Result<EdgeDirection, Error> {
        let record = self.tree(tree);
        let edge = record.sentinel_edge.ok_or(Error::InvalidGraph)?;
        Ok(edge_direction(
            record.node,
            &self.arena.ordered_graph.edges[edge],
        ))
    }
}
