// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{tree,layout}.go.

use super::{Error, GraphArena, TreeId, ViewId};
use crate::fast_hash::FastHashSet;

impl GraphArena {
    fn source_ordered_tree_sentinels(&self, view: ViewId) -> Vec<Option<usize>> {
        let mut sentinels = self.trees(view).keys().copied().collect::<Vec<_>>();
        sentinels
            .sort_unstable_by_key(|&node| node.map_or(0, |node| self.ordered_graph.nodes[node].id));
        sentinels
    }

    pub(crate) fn source_internal_tree_edges(
        &self,
        view: ViewId,
    ) -> Result<FastHashSet<usize>, Error> {
        let mut edges = FastHashSet::default();
        let mut seen = FastHashSet::default();
        let mut pending: Vec<TreeId> = Vec::new();
        for sentinel in self.source_ordered_tree_sentinels(view) {
            for &root in &self.trees(view)[&sentinel] {
                pending.push(root);
                while let Some(tree) = pending.pop() {
                    if !seen.insert(tree) {
                        continue;
                    }
                    let tree = self.tree_records.get(tree.0).ok_or(Error::InvalidGraph)?;
                    if tree.parent.is_some()
                        && let Some(edge) = tree.sentinel_edge
                    {
                        edges.insert(edge);
                    }
                    pending.extend(tree.children.iter().rev().copied());
                }
            }
        }
        Ok(edges)
    }

    pub(crate) fn source_add_isolated_tree_edges(
        &self,
        view: ViewId,
        mut edges: FastHashSet<usize>,
    ) -> Result<FastHashSet<usize>, Error> {
        let trees = self.trees(view);
        for sentinel in self.source_ordered_tree_sentinels(view) {
            let sentinel = sentinel.ok_or(Error::InvalidGraph)?;
            if self.node_state[sentinel].is_container {
                continue;
            }
            let mut connectors = FastHashSet::default();
            for &root in &trees[&Some(sentinel)] {
                let tree = self.tree_records.get(root.0).ok_or(Error::InvalidGraph)?;
                if let Some(edge) = tree.sentinel_edge {
                    connectors.insert(edge);
                }
            }
            if self.ordered_graph.nodes[sentinel]
                .incident_edges
                .iter()
                .all(|edge| connectors.contains(edge))
            {
                edges.extend(connectors);
            }
        }
        Ok(edges)
    }
}
