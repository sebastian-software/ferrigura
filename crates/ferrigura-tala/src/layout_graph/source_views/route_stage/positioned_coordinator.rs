// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go (routeAdditionalEdgesWithResourceLimits).

use std::collections::{HashMap, HashSet};

use super::{
    GraphArena, SourceRouteGuard,
    ovg::{SourceOvgBuild, ports::SourceOvg},
    routing_history::RoutedPath,
};
use crate::Error;

impl GraphArena {
    pub(super) fn seed_source_selected_loops(
        &mut self,
        selected: &[usize],
        new_edges: &HashSet<usize>,
        ovg: &SourceOvg,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(Vec<usize>, Vec<RoutedPath>), Error> {
        let is_loop = |arena: &Self, edge: usize| {
            let edge = &arena.ordered_graph.edges[edge];
            edge.from == edge.to
        };
        if !selected.iter().any(|&edge| is_loop(self, edge)) {
            return Ok((selected.to_vec(), Vec::new()));
        }
        let mut search = Vec::with_capacity(selected.len());
        let mut existing = Vec::new();
        let mut planned = HashSet::new();
        let mut routes = HashMap::new();
        for &edge in selected {
            work.step(stage)?;
            if !is_loop(self, edge) {
                search.push(edge);
                continue;
            }
            let from = self.ordered_graph.edges[edge].from;
            if planned.insert(from) {
                let incident = &self.ordered_graph.nodes[from].incident_edges;
                for _ in 0..2 {
                    work.reserve_sort(stage, incident.len())?;
                }
                for &peer in incident {
                    let saved_points = if !new_edges.contains(&peer) && is_loop(self, peer) {
                        self.port_path(peer).len() as u64
                    } else {
                        0
                    };
                    work.reserve_work(stage, 1 + saved_points)?;
                }
                for route in self.route_source_selected_loops(from, ovg, new_edges)? {
                    routes.insert(route.edge, route);
                }
            }
            let planned = routes.remove(&edge).ok_or(Error::InvalidGraph)?;
            let mut path = RoutedPath::new(edge, planned.points, planned.vertices)?;
            path.ports = planned.ports;
            existing.push(path);
        }
        Ok((search, existing))
    }
}
