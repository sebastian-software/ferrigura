// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{discovery,placement}.go.

use crate::Error;
use crate::layout_graph::source_views::{
    GraphArena, NodeGraphOwnershipJournal, SourceEdgeAbduction, SplitError, SplitOptions, ViewId,
};
use crate::limits::Cancellation;

/// The temporary graph opened by both hierarchy assignment and placement.
/// The local split owners must be unwound before reinstating the source graph.
pub(super) struct ComponentScope<'a> {
    pub(super) arena: &'a mut GraphArena,
    pub(super) abductions: Vec<SourceEdgeAbduction>,
    source: ViewId,
    scoped: ViewId,
    owners: Option<NodeGraphOwnershipJournal>,
}

impl<'a> ComponentScope<'a> {
    pub(super) fn open(
        arena: &'a mut GraphArena,
        source: ViewId,
        root: Option<usize>,
    ) -> (Self, Vec<usize>) {
        let scoped = arena.new_view();
        arena.copy_entities_from(scoped, source);
        let children = arena
            .containers(source)
            .get(&root)
            .cloned()
            .unwrap_or_default();
        arena.view_mut(scoped).nodes = children.clone();
        arena.reset_active_node_owners(scoped);
        let abductions = arena.abduct_container_edges(source, root, scoped);
        (
            Self {
                arena,
                source,
                scoped,
                abductions,
                owners: None,
            },
            children,
        )
    }

    pub(super) fn split(
        &mut self,
        include_nears: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<ViewId>, Error> {
        let (components, owners) = self
            .arena
            .split_subgraphs_with_new_guard(
                self.scoped,
                SplitOptions {
                    include_nears,
                    ..SplitOptions::default()
                },
                cancellation,
            )
            .map_err(SplitError::into_layout_error)?;
        self.owners = Some(owners);
        Ok(components)
    }
}

impl Drop for ComponentScope<'_> {
    fn drop(&mut self) {
        self.arena
            .restore_edge_abductions(self.source, &mut self.abductions);
        if let Some(owners) = self.owners.take() {
            owners.restore(self.arena);
        }
        self.arena.set_node_owners(self.source, self.source);
    }
}
