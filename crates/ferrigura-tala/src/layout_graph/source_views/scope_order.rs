// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/layoutgraph/{graph,node}.go.

use super::{GraphArena, ViewId};

#[derive(Clone, Copy)]
pub(crate) enum ContainerWalkEvent {
    Step,
    Check,
}

impl GraphArena {
    pub(super) fn sort_source_nodes_by_id(&self, nodes: &mut [Option<usize>]) {
        if nodes.len() < 2 {
            return;
        }
        let id = |node: Option<usize>| node.map_or(0, |slot| self.ordered_graph.nodes[slot].id);
        crate::go_sort::sort(nodes, |a, b| id(a) < id(b));
    }

    /// Lists owned containers in reverse depth-first order, excluding the root.
    /// The upstream guarded and unbounded walkers share this traversal.
    pub(crate) fn container_rdfs_order<E>(
        &self,
        view: ViewId,
        root: Option<usize>,
        mut step: impl FnMut() -> Result<(), E>,
    ) -> Result<Vec<usize>, E> {
        self.container_rdfs_order_observed(view, root, |event| match event {
            ContainerWalkEvent::Step => step(),
            ContainerWalkEvent::Check => Ok(()),
        })
    }

    pub(crate) fn container_rdfs_order_observed<E>(
        &self,
        view: ViewId,
        root: Option<usize>,
        mut observe: impl FnMut(ContainerWalkEvent) -> Result<(), E>,
    ) -> Result<Vec<usize>, E> {
        let mut order = Vec::new();
        self.collect_containers(view, root, &mut order, &mut observe)?;
        Ok(order)
    }

    fn collect_containers<E>(
        &self,
        view: ViewId,
        root: Option<usize>,
        order: &mut Vec<usize>,
        observe: &mut impl FnMut(ContainerWalkEvent) -> Result<(), E>,
    ) -> Result<(), E> {
        if root.is_some_and(|node| !self.node_state[node].is_container) {
            return observe(ContainerWalkEvent::Check);
        }
        for &child in self.containers(view).get(&root).into_iter().flatten().rev() {
            observe(ContainerWalkEvent::Step)?;
            if self.node_state[child].is_container {
                self.collect_containers(view, Some(child), order, observe)?;
                order.push(child);
            } else if self.node_state[child].is_cluster_vessel {
                let cluster = self.clusters(view)[&child];
                for &node in self.cluster_records[cluster.0].nodes.iter().rev() {
                    observe(ContainerWalkEvent::Step)?;
                    if self.node_state[node].is_container {
                        self.collect_containers(view, Some(node), order, observe)?;
                        order.push(node);
                    }
                }
            }
        }
        observe(ContainerWalkEvent::Check)
    }
}
