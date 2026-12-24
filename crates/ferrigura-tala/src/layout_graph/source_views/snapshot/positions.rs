// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/{placement/types,packing/combine_snapshot}.go.

use super::{GraphArena, ViewId};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::MAX_NODES;
use crate::limits::{WorkError, WorkGuard};
use crate::{Error, Point};

const SMALL_NODE_SCAN: usize = 32;

#[cfg(test)]
mod tests;

pub(crate) struct SourcePositionSnapshot {
    pub(crate) node: usize,
    pub(crate) owner: Option<ViewId>,
    pub(crate) top_left: Option<Point>,
    position_identity: u64,
}

impl SourcePositionSnapshot {
    pub(crate) fn restore(&self, arena: &mut GraphArena) {
        let state = &mut arena.node_state[self.node];
        state.top_left = self.top_left;
        state.position_identity = self.position_identity;
    }

    pub(crate) fn holds(snapshots: &[Self]) -> impl Fn(usize) -> bool + '_ {
        let indexed = (snapshots.len() > SMALL_NODE_SCAN).then(|| {
            snapshots
                .iter()
                .map(|snapshot| snapshot.node)
                .collect::<FastHashSet<_>>()
        });
        move |node| {
            indexed.as_ref().map_or_else(
                || snapshots.iter().any(|snapshot| snapshot.node == node),
                |slots| slots.contains(&node),
            )
        }
    }
}

impl GraphArena {
    pub(crate) fn snapshot_source_positions(
        &self,
        seeds: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<SourcePositionSnapshot>, Error> {
        self.snapshot_optional_source_positions(seeds.iter().copied().map(Some), work)
    }

    fn snapshot_optional_source_positions(
        &self,
        seeds: impl ExactSizeIterator<Item = Option<usize>>,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<SourcePositionSnapshot>, Error> {
        let mut positions: Vec<SourcePositionSnapshot> = Vec::with_capacity(seeds.len());
        let mut seen = None::<FastHashSet<usize>>;
        let mut queue = Vec::with_capacity(seeds.len());
        let mut enqueue = |node, view, queue: &mut Vec<_>| {
            let known = seen.as_ref().map_or_else(
                || positions.iter().any(|snapshot| snapshot.node == node),
                |slots| slots.contains(&node),
            );
            if known {
                return Ok(());
            }
            if positions.len() >= MAX_NODES {
                return Err(Error::WorkLimit);
            }
            work.step().map_err(WorkError::into_layout_error)?;
            if positions.len() == SMALL_NODE_SCAN {
                seen = Some(positions.iter().map(|snapshot| snapshot.node).collect());
            }
            if let Some(slots) = &mut seen {
                slots.insert(node);
            }
            let state = &self.node_state[node];
            positions.push(SourcePositionSnapshot {
                node,
                owner: state.graph,
                top_left: state.top_left,
                position_identity: state.position_identity,
            });
            queue.push((node, view));
            Ok(())
        };
        for node in seeds.flatten() {
            enqueue(node, self.node_state[node].graph, &mut queue)?;
        }
        let mut index = 0;
        while let Some(&(node, graph)) = queue.get(index) {
            index += 1;
            let Some(view) = graph else { continue };
            let state = &self.node_state[node];
            if state.is_container
                && let Some(children) = self.containers(view).get(&Some(node))
            {
                for &child in children {
                    enqueue(child, graph, &mut queue)?;
                }
            }
            if state.is_cluster_vessel
                && let Some(cluster) = self.clusters(view).get(&node)
            {
                for &child in &self.cluster_records[cluster.0].nodes {
                    enqueue(child, graph, &mut queue)?;
                }
            }
            if let Some(sequence) = self.sequences(view).get(&node) {
                for &child in &self.sequence_records[sequence.0].nodes {
                    enqueue(child, graph, &mut queue)?;
                }
            }
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(positions)
    }
}
