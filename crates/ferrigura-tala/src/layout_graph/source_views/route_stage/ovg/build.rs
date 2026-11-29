// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg.go (buildOVGFromGraphWithGuard).

use std::collections::HashSet;

use super::{SourceOvgBuild, SourceRouteGuard, ports::SourceOvg};
use crate::Error;
use crate::layout_graph::source_views::{GraphArena, ViewId};

impl GraphArena {
    pub(crate) fn build_source_ovg(
        &mut self,
        view: ViewId,
        nearby: &[usize],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<SourceOvg, Error> {
        let built = self.build_source_ovg_steps(view, nearby, work, stage);
        let flushed = work.flush(stage);
        built.and_then(|ovg| flushed.map(|()| ovg))
    }

    fn build_source_ovg_steps(
        &mut self,
        view: ViewId,
        nearby: &[usize],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<SourceOvg, Error> {
        work.check()?;
        let size = self.view(view).nodes.len();
        let capacity = size.checked_add(nearby.len()).ok_or(Error::WorkLimit)?;
        let mut orthogonal = Vec::new();
        orthogonal
            .try_reserve_exact(capacity)
            .map_err(|_| Error::WorkLimit)?;
        orthogonal.extend_from_slice(nearby);

        let ranks = self.source_routing_hierarchies(view, work, stage)?;
        let mut seen = HashSet::new();
        let mut hierarchy_graphs = Vec::new();
        for index in 0..size {
            work.step(stage)?;
            let node = self.view(view).nodes[index];
            if let Some(&hierarchy) = ranks.get(&node) {
                if seen.insert(hierarchy) {
                    hierarchy_graphs
                        .push(self.build_source_hierarchy_ovg(view, hierarchy, work, stage)?);
                }
            } else {
                orthogonal.push(node);
            }
        }
        let mut ovg = SourceOvg::new(orthogonal);
        ovg.add_ports(self, view, work, stage)?;
        for ranked in &hierarchy_graphs {
            work.step(stage)?;
            ovg.merge_ports(self, ranked, work, stage)?;
        }
        ovg.add_intersections(self, view, work, stage)?;
        for ranked in &hierarchy_graphs {
            work.step(stage)?;
            ovg.merge_non_ports(ranked, work, stage)?;
        }
        ovg.add_edge_nodes(self, view, &ranks, work, stage)?;
        self.add_source_tree_vertices(view, &mut ovg, work, stage)?;
        let bounds = ovg.bounds(self, work, stage)?;
        ovg.add_boundary_layers(self, view, bounds, work, stage)?;
        ovg.add_port_boundary_connections(self, view, bounds, work, stage)?;
        ovg.add_corners(self, view, bounds, work, stage)?;
        ovg.add_tunnels(self, view, work, stage)?;
        ovg.connect_nodes(self, view, work, stage)?;
        self.finalize_source_ovg(view, &mut ovg, work, stage)?;
        Ok(ovg)
    }
}

#[cfg(test)]
mod tests;
