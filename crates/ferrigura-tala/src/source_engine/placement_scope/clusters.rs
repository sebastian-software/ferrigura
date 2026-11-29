// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,cluster}.go.

use std::collections::HashMap;

use super::PreparedPlacementScope;
use crate::Error;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::sizeless::{ClusterLink, RelativeBody};

impl PreparedPlacementScope {
    /// Connects each clustered edge to its positioned member while keeping
    /// the vessel as the movable body for the local optimizer.
    pub(super) fn bind_clusters(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        relative: &HashMap<usize, (usize, RelativeBody)>,
    ) -> Result<(), Error> {
        if self.vessel_arrangements.is_empty() {
            self.clusters.clear();
            return Ok(());
        }
        let graph = arena.view(view);
        let mut links = vec![None; graph.edges.len()];
        let edge_indices: HashMap<_, _> = graph.edges.iter().copied().zip(0..).collect();
        for (vessel, &slot) in graph.nodes.iter().enumerate() {
            let Some(&id) = arena.clusters(view).get(&slot) else {
                continue;
            };
            let cluster = &arena.cluster_records[id.0];
            let arrangement = cluster.arrangement.ok_or(Error::InvalidGraph)?;
            let external = arena.cluster_external_connected_nodes(id)?;
            for abduction in &cluster.abductions {
                let Some(&edge_index) = edge_indices.get(&abduction.edge) else {
                    continue;
                };
                let (member, peer) = match (abduction.original_from, abduction.original_to) {
                    (Some(member), None) => (member, arena.ordered_graph.edges[abduction.edge].to),
                    (None, Some(member)) => {
                        (member, arena.ordered_graph.edges[abduction.edge].from)
                    }
                    _ => continue,
                };
                let &(_, body) = relative.get(&member).ok_or(Error::InvalidGraph)?;
                let other_external = match external.as_slice() {
                    [first, second] if *first == peer => self.by_slot[*second],
                    [first, second] if *second == peer => self.by_slot[*first],
                    _ => None,
                };
                let link = ClusterLink {
                    member: body.id,
                    vessel,
                    arrangement,
                    member_offset: body.position,
                    member_width: body.width,
                    member_height: body.height,
                    other_external,
                };
                if links[edge_index].replace(link).is_some() {
                    return Err(Error::UnsupportedGraph);
                }
            }
        }
        self.clusters = links;
        Ok(())
    }
}
