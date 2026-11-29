// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::{GraphArena, SourceRouteGuard, ViewId};
use crate::layout_graph::geometry::{rectangle_centerline, segment_intersects_box};
use crate::limits::Cancellation;
use crate::{Error, Point};

pub(super) mod proof;

#[cfg(test)]
mod tests;

const STAGE: &str = "Crosshatch";

impl GraphArena {
    pub(crate) fn crosshatch_source_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.run_source_route_stage(view, &[], STAGE, cancellation, |arena, guard| {
            arena.crosshatch(view, guard)
        })
    }

    fn crosshatch(&mut self, view: ViewId, guard: &mut SourceRouteGuard<'_>) -> Result<(), Error> {
        let mut vessels = Vec::with_capacity(self.clusters(view).len());
        for &vessel in self.clusters(view).keys() {
            guard.step()?;
            vessels.push(vessel);
        }
        vessels.sort_by_key(|&vessel| self.ordered_graph.nodes[vessel].id);
        for vessel in vessels {
            guard.step()?;
            let cluster = self.clusters(view)[&vessel];
            let record = &self.cluster_records[cluster.0];
            for _ in &record.abductions {
                guard.step()?;
            }
            if record.abductions.len() < 2 {
                continue;
            }
            let mut groups = HashMap::<_, PortGroup>::new();
            let mut unindexable_ports = 0;
            for abduction in &record.abductions {
                guard.step()?;
                let slot = abduction.edge;
                let edge = &self.ordered_graph.edges[slot];
                let points = self.edge_routes.get(&slot);
                for &member in &record.nodes {
                    guard.step()?;
                    let port = if edge.from == member {
                        points.and_then(|route| route.first())
                    } else if edge.to == member {
                        points.and_then(|route| route.last())
                    } else {
                        continue;
                    };
                    if let Some(&port) = port {
                        if port.x.is_nan() || port.y.is_nan() {
                            // An unmatchable Go map key is still charged once.
                            unindexable_ports += 1;
                        } else {
                            groups
                                .entry([port_key(port.x), port_key(port.y)])
                                .or_insert_with(|| PortGroup {
                                    port,
                                    edges: Vec::new(),
                                })
                                .edges
                                .push(slot);
                        }
                    }
                    break;
                }
            }
            let mut sorted = Vec::with_capacity(groups.len());
            for group in groups.into_values() {
                guard.step()?;
                sorted.push(group);
            }
            for _ in 0..unindexable_ports {
                guard.step()?;
            }
            sorted.sort_by(|first, second| compare_ports(first.port, second.port));
            for group in sorted.into_iter().filter(|group| group.edges.len() > 1) {
                for edge in group.edges {
                    self.convert_crosshatch_edge(view, edge, guard)?;
                }
            }
        }
        Ok(())
    }

    fn convert_crosshatch_edge(
        &mut self,
        view: ViewId,
        slot: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        guard.step()?;
        let edge = &self.ordered_graph.edges[slot];
        let from = self.node_box(edge.from)?.ok_or(Error::InvalidGraph)?;
        let to = self.node_box(edge.to)?.ok_or(Error::InvalidGraph)?;
        let [start, end] = rectangle_centerline(from, to);
        for &node in &self.view(view).nodes {
            guard.step()?;
            let source = self.is_source_route_descendant(edge.from, node, guard)?;
            let target = self.is_source_route_descendant(edge.to, node, guard)?;
            if source || target {
                continue;
            }
            let bounds = self
                .node_box(node)?
                .map(|bounds| [[bounds.x, bounds.right()], [bounds.y, bounds.bottom()]]);
            if segment_intersects_box(Some(start), Some(end), bounds) {
                return Ok(());
            }
        }
        guard.finish()?;
        self.edge_routes.insert(slot, vec![start, end]);
        guard.finish()
    }
}

struct PortGroup {
    port: Point,
    edges: Vec<usize>,
}

fn compare_ports(first: Point, second: Point) -> Ordering {
    first
        .x
        .partial_cmp(&second.x)
        .expect("non-NaN port x")
        .then_with(|| first.y.partial_cmp(&second.y).expect("non-NaN port y"))
}

fn port_key(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}
