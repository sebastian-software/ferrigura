// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/proximity/common_uncle.go, internal/placement/stages.go.

use std::convert::Infallible;
use std::sync::Arc;

use super::{CommonUncleSiblings, GraphArena, ViewId};
use crate::fast_hash::FastHashMap;

impl GraphArena {
    #[cfg(test)]
    pub(crate) fn install_prior_common_uncle_table(
        &mut self,
        view: ViewId,
        node: usize,
        siblings: Vec<usize>,
    ) -> usize {
        let table = self
            .tables
            .common_uncle_siblings
            .insert(FastHashMap::from_iter([(node, Arc::new(siblings.into()))]));
        self.view_mut(view).entities.common_uncle_siblings = Some(table);
        table
    }

    #[cfg(test)]
    pub(crate) fn common_uncle_table_handle(&self, view: ViewId) -> Option<usize> {
        self.view(view).entities.common_uncle_siblings
    }

    pub(crate) fn common_uncle_siblings(&self, view: ViewId, node: usize) -> Option<&[usize]> {
        let handle = self.view(view).entities.common_uncle_siblings?;
        self.tables
            .common_uncle_siblings
            .get(handle)
            .get(&node)
            .map(|siblings| siblings.as_slice())
    }

    /// Installs one graph-owned table before Place snapshots node owners; its
    /// shared child views retain the table identity they copied.
    pub(crate) fn with_common_uncle_siblings<T, E>(
        &mut self,
        view: ViewId,
        place: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let prior = self.view(view).entities.common_uncle_siblings;
        let siblings = self.compute_common_uncle_siblings(view);
        let handle = self.tables.common_uncle_siblings.insert(siblings);
        self.view_mut(view).entities.common_uncle_siblings = Some(handle);
        let mut transaction = CommonUnclePlacement {
            arena: self,
            view,
            prior,
        };
        let result = place(transaction.arena);
        if result.is_ok() {
            transaction.prior = None;
        }
        result
    }

    fn compute_common_uncle_siblings(&self, view: ViewId) -> CommonUncleSiblings {
        let mut first_seen = FastHashMap::default();
        let mut by_uncle = FastHashMap::<usize, Vec<usize>>::default();
        let mut ordered_uncles = Vec::new();
        let mut common = CommonUncleSiblings::default();
        let walk = self.container_rdfs_order(view, None, || Ok::<(), Infallible>(()));
        for container in walk.unwrap() {
            let parent = self.ordered_graph.nodes[container].parent;
            for &child in self
                .containers(view)
                .get(&Some(container))
                .into_iter()
                .flatten()
            {
                for &edge in &self.ordered_graph.nodes[child].incident_edges {
                    let edge = &self.ordered_graph.edges[edge];
                    let adjacent = if edge.from == child {
                        edge.to
                    } else {
                        edge.from
                    };
                    if self.ordered_graph.nodes[adjacent].parent != parent {
                        continue;
                    }
                    let siblings = by_uncle.entry(adjacent).or_insert_with(|| {
                        let first = first_seen.len();
                        first_seen.entry(adjacent).or_insert(first);
                        ordered_uncles.push(adjacent);
                        Vec::new()
                    });
                    if siblings.last() != Some(&child) {
                        siblings.push(child);
                    }
                }
            }
            ordered_uncles.sort_unstable_by_key(|uncle| first_seen[uncle]);
            for uncle in ordered_uncles.drain(..) {
                let siblings = by_uncle.remove(&uncle).expect("recorded sibling group");
                if siblings.len() < 2 {
                    continue;
                }
                let siblings = Arc::new(super::TopologySlice::from(siblings));
                for &child in siblings.iter() {
                    if common
                        .get(&child)
                        .is_none_or(|group| group.len() < siblings.len())
                    {
                        common.insert(child, Arc::clone(&siblings));
                    }
                }
            }
        }
        common
    }
}

struct CommonUnclePlacement<'a> {
    arena: &'a mut GraphArena,
    view: ViewId,
    prior: Option<usize>,
}

impl Drop for CommonUnclePlacement<'_> {
    fn drop(&mut self) {
        self.arena
            .view_mut(self.view)
            .entities
            .common_uncle_siblings = self.prior;
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

    use super::super::tests::arena;
    use super::*;

    fn graph(parents: &[Option<usize>], edges: &[[usize; 2]]) -> GraphArena {
        let mut graph = arena(parents.len(), edges);
        let root = graph.root();
        graph.containers_mut(root).clear();
        for (node, &parent) in parents.iter().enumerate() {
            graph
                .containers_mut(root)
                .entry(parent)
                .or_default()
                .push(node);
            graph.ordered_graph.nodes[node].parent = parent;
            if let Some(parent) = parent {
                graph.node_state[parent].is_container = true;
            }
        }
        graph
    }

    #[test]
    fn common_uncle_ties_preserve_first_discovery_across_owned_containers() {
        let graph = graph(
            &[None, None, None, None, Some(1), Some(0), Some(0), Some(0)],
            &[[4, 2], [5, 3], [5, 2], [5, 3], [6, 3], [7, 2]],
        );
        let groups = graph.compute_common_uncle_siblings(graph.root());
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[&5].as_slice(), [5, 7]);
        assert_eq!(groups[&6].as_slice(), [5, 6]);
        assert_eq!(groups[&7].as_slice(), [5, 7]);
        assert!(Arc::ptr_eq(&groups[&5], &groups[&7]));
    }

    #[test]
    fn common_uncle_cost_inputs_retain_the_full_largest_group() {
        let graph = graph(
            &[None, Some(0), Some(0), Some(0), None],
            &[[1, 4], [2, 4], [3, 4]],
        );
        let groups = graph.compute_common_uncle_siblings(graph.root());
        for sibling in [1, 2, 3] {
            assert_eq!(groups[&sibling].as_slice(), [1, 2, 3]);
        }
    }

    #[test]
    fn placement_preserves_prior_common_uncle_table_handle_on_error_and_panic() {
        let mut graph = graph(&[None, Some(0), Some(0), None], &[[1, 3], [2, 3]]);
        let root = graph.root();
        let prior = graph
            .tables
            .common_uncle_siblings
            .insert(FastHashMap::from_iter([(3, Arc::new(vec![0].into()))]));
        graph.view_mut(root).entities.common_uncle_siblings = Some(prior);

        let mut temporary = None;
        assert_eq!(
            graph.with_common_uncle_siblings(root, |arena| {
                assert_eq!(arena.common_uncle_siblings(root, 1), Some(&[1, 2][..]));
                let child = arena.new_view();
                arena.copy_entities_from(child, root);
                temporary = Some(child);
                Err::<(), _>("cancel")
            }),
            Err("cancel")
        );
        assert_eq!(graph.view(root).entities.common_uncle_siblings, Some(prior));
        assert_eq!(
            graph.common_uncle_siblings(temporary.unwrap(), 2),
            Some(&[1, 2][..])
        );

        let payload = catch_unwind(AssertUnwindSafe(|| {
            graph.with_common_uncle_siblings(root, |_| -> Result<(), ()> { panic_any(79_u32) })
        }))
        .unwrap_err();
        assert_eq!(payload.downcast_ref::<u32>(), Some(&79));
        assert_eq!(graph.view(root).entities.common_uncle_siblings, Some(prior));

        graph
            .with_common_uncle_siblings(root, |_| Ok::<(), ()>(()))
            .unwrap();
        assert_eq!(graph.view(root).entities.common_uncle_siblings, None);
    }
}
