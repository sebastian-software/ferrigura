// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sized_optimizer.go.

use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::geometry::go_max;
use crate::layout_graph::source_views::{
    SourceEdgeAbduction, cluster_optimization::source_mul_add,
};

#[derive(Default)]
pub(crate) struct SizedMedianScratch {
    pub(crate) protruding: Vec<usize>,
    adjacent: Vec<usize>,
}

#[derive(Clone, Copy)]
pub(crate) struct SizedMedianRequest<'a> {
    pub(crate) view: ViewId,
    pub(crate) node: usize,
    pub(crate) abductions: &'a [SourceEdgeAbduction],
    pub(crate) temperature: f64,
}

impl SizedMedianScratch {
    pub(crate) fn factor_children(
        &mut self,
        node: usize,
        abductions: &[SourceEdgeAbduction],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        self.protruding.clear();
        for abduction in abductions {
            work.step()?;
            if abduction.current_from == Some(node)
                && let Some(from) = abduction.original_from
            {
                self.protruding.push(from);
            }
            if abduction.current_to == Some(node)
                && let Some(to) = abduction.original_to
            {
                self.protruding.push(to);
            }
        }
        Ok(())
    }

    pub(crate) fn candidate_point(
        &mut self,
        arena: &GraphArena,
        input: SizedMedianRequest<'_>,
        rng: &mut GoRand,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Point, GuardedOptimizerError> {
        let SizedMedianRequest {
            view,
            node,
            abductions,
            temperature,
        } = input;
        let cell = arena.view(view).cell_size;
        let body = &arena.ordered_graph.nodes[node];
        let extent = [body.width / cell, body.height / cell];
        arena.optimizer_adjacents(node, abductions, &mut self.adjacent, work)?;
        let mut median = arena.optimizer_median(&self.adjacent, true, work)?;
        let origin = arena.optimizer_fixed_origin(view, arena.owning_container(node), work)?;
        let floor = origin.map(|point| Point {
            x: point.x / cell,
            y: point.y / cell,
        });
        if let Some(floor) = floor {
            if median.x < floor.x {
                median.x = floor.x + temperature * extent[0];
            }
            if median.y < floor.y {
                median.y = floor.y + temperature * extent[1];
            }
        }
        for (axis, extent) in [&mut median.x, &mut median.y].into_iter().zip(extent) {
            *axis += source_mul_add(
                rng.float64(),
                2.0 * temperature * extent,
                -temperature * extent,
            );
        }
        if !self.protruding.is_empty() {
            let median_children = arena.optimizer_median(&self.protruding, true, work)?;
            let point = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            median.x -= median_children.x - point.x / cell;
            median.y -= median_children.y - point.y / cell;
        }
        if let Some(floor) = floor {
            median.x = go_max(median.x, floor.x);
            median.y = go_max(median.y, floor.y);
        }
        Ok(Point {
            x: (median.x * cell).round(),
            y: (median.y * cell).round(),
        })
    }
}
