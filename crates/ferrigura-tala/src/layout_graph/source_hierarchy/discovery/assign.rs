// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/discovery.go.

use std::collections::HashSet;

use super::Discovery;
use crate::Error;
use crate::layout_graph::source_views::{
    GraphArena, HierarchyId, SnapshotError, SplitError, SplitOptions, ViewId,
};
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
    pub(crate) fn assign(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        root: Option<usize>,
        candidates: &HashSet<usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.assign_with_transaction_work(arena, view, root, candidates, cancellation, None)
    }

    pub(in crate::layout_graph::source_hierarchy) fn assign_with_transaction_work<'a>(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        root: Option<usize>,
        candidates: &HashSet<usize>,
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
        candidates: &HashSet<usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let force = root.map_or(arena.view(source).is_root_hierarchy, |node| {
            arena.node_state[node].force_hierarchy
        });
        let children = arena
            .containers(source)
            .get(&root)
            .cloned()
            .unwrap_or_default();
        let scoped = arena.new_view();
        arena.copy_entities_from(scoped, source);
        arena.view_mut(scoped).nodes = children.clone();
        arena.reset_active_node_owners(scoped);
        let mut abductions = arena.abduct_container_edges(source, root, scoped);
        for child in children {
            if arena.node_state[child].is_container && !candidates.contains(&child) {
                self.assign_scope(arena, source, Some(child), candidates, cancellation)?;
            }
        }

        let (components, graph_references) = arena
            .split_subgraphs_with_new_guard(scoped, SplitOptions::default(), cancellation)
            .map_err(SplitError::into_layout_error)?;
        for component in components {
            let Some(mut hierarchy) = self.build(
                arena,
                component,
                force,
                candidates,
                &abductions,
                cancellation,
            )?
            else {
                continue;
            };
            let id = HierarchyId(arena.hierarchy_records.len());
            for index in 0..arena.view(component).nodes.len() {
                let node = arena.view(component).nodes[index];
                arena.node_state[node].hierarchy = Some(id);
                let level = hierarchy.levels.get(&node).copied().unwrap_or(0);
                for descendant in arena.all_descendants(source, Some(node), false) {
                    hierarchy.levels.insert(descendant, level);
                    arena.node_state[descendant].hierarchy = Some(id);
                }
            }
            arena.hierarchy_records.push(hierarchy);
        }

        arena.restore_edge_abductions(source, &mut abductions);
        graph_references.restore(arena);
        arena.reset_active_node_owners(source);
        Ok(())
    }
}

fn clear_memberships(
    arena: &mut GraphArena,
    owned: &HashSet<usize>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut previous = HashSet::new();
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
