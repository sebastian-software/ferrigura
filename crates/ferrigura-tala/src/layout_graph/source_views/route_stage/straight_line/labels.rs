// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,standalone_route_guard}.go.

use super::super::{
    cost::source_add_product,
    route_caption_cost::{SourceRouteCaption, source_caption_route_overlaps, source_caption_veto},
};
use super::{Error, GraphArena, LineSelector, Point, SourceRouteWork};

impl GraphArena {
    pub(super) fn line_peer_labels(
        &self,
        edge: usize,
        peers: &[usize],
        label_paths: Option<&[&[Point]]>,
        work: &mut impl SourceRouteWork,
    ) -> Result<Vec<SourceRouteCaption>, Error> {
        let mut labels = Vec::new();
        for (index, &other) in peers.iter().enumerate() {
            work.step()?;
            if other == edge {
                continue;
            }
            let path = label_paths.map_or_else(
                || Ok(self.port_path(other)),
                |paths| paths.get(index).copied().ok_or(Error::InvalidGraph),
            )?;
            if path.is_empty() {
                continue;
            }
            work.add(path.len() as u64)?;
            for end in 0..2 {
                if let Some(label) = self.source_position_route_caption(other, end, path)? {
                    labels.push(label);
                }
            }
        }
        Ok(labels)
    }
}

impl LineSelector<'_> {
    pub(super) fn positioned_label_cost(
        &mut self,
        label: &SourceRouteCaption,
        other_edges: &[usize],
        work: &mut impl SourceRouteWork,
    ) -> Result<f64, Error> {
        if source_caption_veto(label, &self.positioned_labels, work)? {
            return Ok(f64::INFINITY);
        }

        let neighbors = self
            .arena
            .source_caption_node_overlaps(label, &self.label_nodes, work)?;
        let owner = self.arena.node_state[self.owners[0]]
            .graph
            .ok_or(Error::InvalidGraph)?;
        let cost = 4.0 * self.arena.source_turn_cost(owner) * f64::from(neighbors);
        let routes = other_edges
            .iter()
            .map(|&other| (other, self.arena.port_path(other)));
        let overlaps = source_caption_route_overlaps(label, routes, work)?;
        Ok(source_add_product(
            cost,
            self.arena.source_turn_cost(owner),
            f64::from(overlaps),
        ))
    }
}
