// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/discovery.go.

use super::super::scope::ComponentScope;
use super::Discovery;
use crate::Error;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::source_views::{GraphArena, HierarchyId, SnapshotError, ViewId};
use crate::limits::{Cancellation, WorkError, WorkGuard};

const TRANSACTION_WORK_LIMIT: i64 = 1_000_000_000;

struct AssignError(Error);

impl From<SnapshotError> for AssignError {
    fn from(error: SnapshotError) -> Self {
        Self(error.into_layout_error())
    }
}

impl Discovery {
    /// Discovers a hierarchy in every source component that admits it. Node
    /// ownership, abductions and prior rank maps participate in one rollback.
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn assign(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        root: Option<usize>,
        candidates: &FastHashSet<usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.assign_with_transaction_work(arena, view, root, candidates, cancellation, None)
    }

    pub(in crate::layout_graph::source_hierarchy) fn assign_with_transaction_work<'a>(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        root: Option<usize>,
        candidates: &FastHashSet<usize>,
        cancellation: Cancellation<'a>,
        shared: Option<&mut WorkGuard<'a>>,
    ) -> Result<(), Error> {
        self.used_directed_split_join = false;
        arena
            .validate_source_view(view, cancellation, "AssignNodeHierarchy")
            .map_err(|error| error.into_layout_error())?;
        let mut owned;
        let work = match shared {
            Some(work) => {
                work.finish().map_err(WorkError::into_layout_error)?;
                work
            }
            None => {
                owned = WorkGuard::new(
                    cancellation,
                    "AssignNodeHierarchyTransactions",
                    TRANSACTION_WORK_LIMIT,
                )
                .map_err(WorkError::into_layout_error)?;
                &mut owned
            }
        };
        arena
            .topology_transaction_with_owned_nodes(view, work, |arena, work, owned| {
                clear_memberships(arena, &owned, work).map_err(AssignError)?;
                #[cfg(test)]
                super::super::atomicity_tests::checkpoint(arena);

                self.assign_scope(arena, view, root, candidates, cancellation)
                    .map_err(AssignError)?;
                work.finish()
                    .map_err(|error| AssignError(error.into_layout_error()))
            })
            .map_err(|error: AssignError| error.0)
    }

    fn assign_scope(
        &mut self,
        arena: &mut GraphArena,
        source: ViewId,
        root: Option<usize>,
        candidates: &FastHashSet<usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let force = root.map_or(arena.view(source).is_root_hierarchy, |node| {
            arena.node_state[node].force_hierarchy
        });
        let (mut scope, children) = ComponentScope::open(arena, source, root);
        for child in children {
            if scope.arena.node_state[child].is_container && !candidates.contains(&child) {
                self.assign_scope(scope.arena, source, Some(child), candidates, cancellation)?;
            }
        }

        for component in scope.split(false, cancellation)? {
            let Some(mut hierarchy) = self.build(
                scope.arena,
                component,
                force,
                candidates,
                &scope.abductions,
                cancellation,
            )?
            else {
                continue;
            };
            let id = HierarchyId(scope.arena.hierarchy_records.len());
            for index in 0..scope.arena.view(component).nodes.len() {
                let node = scope.arena.view(component).nodes[index];
                scope.arena.node_state[node].hierarchy = Some(id);
                let level = hierarchy.levels.get(&node).copied().unwrap_or(0);
                for descendant in scope.arena.all_descendants(source, Some(node), false) {
                    hierarchy.levels.insert(descendant, level);
                    scope.arena.node_state[descendant].hierarchy = Some(id);
                }
            }
            scope.arena.hierarchy_records.push(hierarchy);
            #[cfg(test)]
            super::super::atomicity_tests::checkpoint(scope.arena);
        }

        Ok(())
    }
}

fn clear_memberships(
    arena: &mut GraphArena,
    owned: &FastHashSet<usize>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut previous = FastHashSet::default();
    for &node in owned {
        work.step().map_err(WorkError::into_layout_error)?;
        previous.extend(arena.node_state[node].hierarchy);
    }
    for id in previous {
        let levels = &mut arena.hierarchy_records[id.0].levels;
        let mut remove = Vec::new();
        for &node in levels.keys() {
            work.step().map_err(WorkError::into_layout_error)?;
            if owned.contains(&node) {
                remove.push(node);
            }
        }
        for node in remove {
            levels.remove(&node);
        }
    }
    for &node in owned {
        work.step().map_err(WorkError::into_layout_error)?;
        arena.node_state[node].hierarchy = None;
    }
    Ok(())
}
