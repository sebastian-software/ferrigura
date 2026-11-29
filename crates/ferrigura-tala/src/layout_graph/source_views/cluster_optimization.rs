// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{cluster_connections,cluster_optimization}.go
// and internal/grouping/clusters.go.

use std::collections::HashSet;

use super::{ClusterId, GraphArena, PlacementCandidate, PlacementTransactionOptions, ViewId};
use crate::geometry::Box;
use crate::layout_graph::bounds::fixed_bounding_box_values;
use crate::layout_graph::{
    Arrangement,
    geometry::{go_max, go_min, interval_gap},
    leaf_clusters::NODE_GAP,
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

pub(super) mod proof;
mod stage;

#[derive(Clone, Copy)]
pub(crate) struct ClusterFlip {
    pub(crate) owner: ViewId,
    pub(crate) original_size: [f64; 2],
}

impl GraphArena {
    /// Connected, positioned outside endpoints in the original abduction
    /// order. Their current view must be the first member's current view.
    pub(crate) fn cluster_external_connected_nodes(
        &self,
        cluster: ClusterId,
    ) -> Result<Vec<usize>, Error> {
        let record = self
            .cluster_records
            .get(cluster.0)
            .ok_or(Error::InvalidGraph)?;
        let &first = record.nodes.first().ok_or(Error::InvalidGraph)?;
        let current = self.node_state[first].graph;
        let mut external = Vec::new();
        let mut seen = HashSet::new();
        for abduction in &record.abductions {
            let outside = match (abduction.original_from, abduction.original_to) {
                (None, Some(_)) => abduction.current_from.ok_or(Error::InvalidGraph)?,
                (Some(_), None) => abduction.current_to.ok_or(Error::InvalidGraph)?,
                _ => continue,
            };
            let state = self.node_state.get(outside).ok_or(Error::InvalidGraph)?;
            if state.top_left.is_some() && state.graph == current && seen.insert(outside) {
                external.push(outside);
            }
        }
        Ok(external)
    }

    pub(crate) fn preferred_cluster_arrangement(
        &self,
        cluster: ClusterId,
    ) -> Result<Option<Arrangement>, Error> {
        let record = self
            .cluster_records
            .get(cluster.0)
            .ok_or(Error::InvalidGraph)?;
        let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
        let external = self.cluster_external_connected_nodes(cluster)?;
        let Some(body) = self.node_box(vessel)? else {
            return Ok(record.desired_arrangement);
        };
        let mut horizontal = 0;
        let mut vertical = 0;
        for node in external {
            let other = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
            let [x, y] = separated_axes(body, other);
            if x && y {
                let dx = (center(body.x, body.width) - center(other.x, other.width)).abs();
                let dy = (center(body.y, body.height) - center(other.y, other.height)).abs();
                horizontal += usize::from(dx > dy);
                vertical += usize::from(dy > dx);
            } else {
                horizontal += usize::from(x);
                vertical += usize::from(y);
            }
        }
        Ok(match horizontal.cmp(&vertical) {
            std::cmp::Ordering::Less => Some(Arrangement::Row),
            std::cmp::Ordering::Equal => record.desired_arrangement,
            std::cmp::Ordering::Greater => Some(Arrangement::Column),
        })
    }

    /// Performs the existing transaction-guard poll and publishes the source
    /// preference before any transaction snapshot is taken.
    pub(crate) fn prepare_cluster_flip(
        &mut self,
        cluster: ClusterId,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<ClusterFlip>, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        let desired = self.preferred_cluster_arrangement(cluster)?;
        let record = &mut self.cluster_records[cluster.0];
        record.desired_arrangement = desired;
        if record.arrangement == desired {
            return Ok(None);
        }
        let body = &self.ordered_graph.nodes[record.vessel.ok_or(Error::InvalidGraph)?];
        Ok(Some(ClusterFlip {
            owner: record.owner.ok_or(Error::InvalidGraph)?,
            original_size: [body.width, body.height],
        }))
    }

    /// Runs the local-placement flip-only variant with the shared request guard.
    pub(crate) fn optimize_cluster_flip(
        &mut self,
        cluster: ClusterId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let Some(request) = self.prepare_cluster_flip(cluster, work)? else {
            return Ok(false);
        };
        let options = PlacementTransactionOptions {
            affect_containers: true,
            ..PlacementTransactionOptions::default()
        };
        let mut transaction = self.begin_placement_transaction(request.owner, options, work)?;
        for center in [true, false] {
            let outcome = transaction.commit(self, cancellation, work, |arena, _| {
                arena.apply_cluster_flip(cluster, request.original_size, center)?;
                Ok(PlacementCandidate::Accepted)
            })?;
            if outcome == PlacementCandidate::Accepted {
                transaction.update_state(self, work)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Applies the source transaction operation's candidate. The caller owns
    /// transaction acceptance, rollback, and retry around the top-left.
    pub(crate) fn apply_cluster_flip(
        &mut self,
        cluster: ClusterId,
        original_size: [f64; 2],
        center_trial: bool,
    ) -> Result<(), Error> {
        let record = self
            .cluster_records
            .get(cluster.0)
            .ok_or(Error::InvalidGraph)?;
        let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
        let container = record.container;
        let owner = record.owner.ok_or(Error::InvalidGraph)?;
        let arrangement = record.arrangement.map(|arrangement| match arrangement {
            Arrangement::Row => Arrangement::Column,
            Arrangement::Column => Arrangement::Row,
        });
        let padding = self.cluster_padding_between(
            &record.nodes,
            arrangement.unwrap_or(Arrangement::Column),
            true,
        )?;
        self.cluster_records[cluster.0].arrangement = arrangement;
        self.cluster_records[cluster.0].padding = padding;
        self.sync_cluster_geometry(cluster)?;
        if center_trial && let Some(arrangement) = arrangement {
            let body = &self.ordered_graph.nodes[vessel];
            let delta = match arrangement {
                Arrangement::Row => Point {
                    x: ((original_size[0] - body.width) / 2.0).round(),
                    y: 0.0,
                },
                Arrangement::Column => Point {
                    x: 0.0,
                    y: ((original_size[1] - body.height) / 2.0).round(),
                },
            };
            self.move_node_with_children(vessel, delta)?;
        }
        if let Some(container) = container.filter(|&node| self.node_state[node].top_left.is_some())
        {
            let children = self
                .containers(owner)
                .get(&Some(container))
                .map_or(&[][..], Vec::as_slice);
            let (min, max) = fixed_bounding_box_values(children, |slot| self.bounds_node(slot))
                .map_err(|error| error.into_layout_error())?;
            let padding = self.container_padding(owner, Some(container), false);
            let [width, height] =
                self.fitted_dimensions(container, [max.x - min.x, max.y - min.y], padding);
            let body = &mut self.ordered_graph.nodes[container];
            body.width = width;
            body.height = height;
            self.position_container_children(container, true)?;
        }
        Ok(())
    }

    pub(in crate::layout_graph) fn cluster_average_size(&self, nodes: &[usize]) -> [f64; 2] {
        let mut totals = [0.0; 2];
        for &node in nodes {
            let body = &self.ordered_graph.nodes[node];
            totals[0] += body.width;
            totals[1] += body.height;
        }
        let count = f64::from(u32::try_from(nodes.len()).expect("source graph node bound"));
        totals.map(|total| (total / count).round())
    }

    pub(crate) fn cluster_padding_between(
        &self,
        nodes: &[usize],
        arrangement: Arrangement,
        consider_positions: bool,
    ) -> Result<f64, Error> {
        let axis = usize::from(arrangement == Arrangement::Column);
        let mut proposed = go_max(
            NODE_GAP,
            self.cluster_average_size(nodes)[axis].ceil() * 0.1,
        );
        let mut max_caption = 0.0;
        let mut has_icon = false;
        for &node in nodes {
            has_icon |= self.icon_position(node).is_some();
            if let Some(label) = &self.ordered_graph.nodes[node].label {
                max_caption = go_max(max_caption, [label.width, label.height][axis]);
            }
        }
        if has_icon {
            proposed = go_max(proposed, 2.0 * crate::label_geometry::PADDING + max_caption);
        }
        if consider_positions && nodes.len() > 1 {
            let mut total = 0.0;
            for pair in nodes.windows(2) {
                let a = self.node_box(pair[0])?.ok_or(Error::InvalidGraph)?;
                let b = self.node_box(pair[1])?.ok_or(Error::InvalidGraph)?;
                total += distance_between_boxes(a, b);
            }
            let spacing =
                total / f64::from(u32::try_from(nodes.len() - 1).map_err(|_| Error::WorkLimit)?);
            if spacing > 0.0 {
                proposed = go_min(spacing, proposed);
            }
        }
        Ok(proposed.round())
    }
}

fn separated_axes(a: Box, b: Box) -> [bool; 2] {
    [
        a.right() < b.x || b.right() < a.x,
        a.bottom() < b.y || b.bottom() < a.y,
    ]
}

fn distance_between_boxes(a: Box, b: Box) -> f64 {
    let x = interval_gap([a.x, a.right()], [b.x, b.right()]);
    let y = interval_gap([a.y, a.bottom()], [b.y, b.bottom()]);
    if x == 0.0 {
        y.abs()
    } else if y == 0.0 {
        x.abs()
    } else {
        source_mul_add(y, y, x * x).sqrt()
    }
}

fn center(start: f64, size: f64) -> f64 {
    source_mul_add(size, 0.5, start)
}

pub(crate) fn source_mul_add(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}
