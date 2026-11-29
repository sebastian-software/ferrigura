// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/{placement/types,packing/combine_snapshot}.go.

use std::collections::HashSet;

use super::{GraphArena, ViewId};
use crate::layout_graph::MAX_NODES;
use crate::limits::{WorkError, WorkGuard};
use crate::{Error, Point};

pub(crate) struct SourcePositionSnapshot {
    pub(crate) node: usize,
    pub(crate) owner: Option<ViewId>,
    pub(crate) top_left: Option<Point>,
}

impl GraphArena {
    pub(crate) fn snapshot_source_positions(
        &self,
        seeds: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<SourcePositionSnapshot>, Error> {
        let mut positions = Vec::with_capacity(seeds.len());
        let mut seen = HashSet::new();
        let mut queue = Vec::with_capacity(seeds.len());
        let mut enqueue = |node, view, queue: &mut Vec<_>| {
            if seen.insert(node) {
                if seen.len() > MAX_NODES {
                    return Err(Error::WorkLimit);
                }
                work.step().map_err(WorkError::into_layout_error)?;
                let state = &self.node_state[node];
                positions.push(SourcePositionSnapshot {
                    node,
                    owner: state.graph,
                    top_left: state.top_left,
                });
                queue.push((node, view));
            }
            Ok(())
        };
        for &node in seeds {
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
