// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{cluster_connections,cluster_optimization}.go.

use super::super::snapshot::placement_transaction::PlacementOperations;
use std::convert::Infallible;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{Arrangement, ClusterId, GraphArena, ViewId, source_mul_add};
use crate::geometry::Box;
use crate::layout_graph::source_views::{
    PlacementCandidate, PlacementCostRollback, PlacementGeometryContext, PlacementTransaction,
    PlacementTransactionOptions, scoring::SourceEdgeLengthOptions,
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

#[derive(Clone, Copy)]
enum Alignment {
    Vessel,
    ConnectedNodes,
}

struct ClusterRollback {
    view: ViewId,
    cell_size: f64,
    geometry: Option<PlacementGeometryContext>,
    desired: Option<(ClusterId, Option<Arrangement>)>,
    costs: PlacementCostRollback,
}

impl ClusterRollback {
    fn new(arena: &GraphArena, view: ViewId) -> Self {
        Self {
            view,
            cell_size: arena.view(view).cell_size,
            geometry: None,
            desired: None,
            costs: PlacementCostRollback::new(arena, view),
        }
    }

    fn record_desired(
        &mut self,
        arena: &GraphArena,
        cluster: ClusterId,
        next: Option<Arrangement>,
    ) {
        let previous = arena.cluster_records[cluster.0].desired_arrangement;
        if self.geometry.is_none() && self.desired.is_none() && previous != next {
            self.desired = Some((cluster, previous));
        }
    }

    fn record_transaction(&mut self, transaction: &PlacementTransaction) -> bool {
        if self.geometry.is_some() {
            return false;
        }
        self.geometry = Some(transaction.preserve_geometry_context());
        true
    }

    fn restore(self, arena: &mut GraphArena) {
        if let Some(geometry) = self.geometry {
            geometry.restore(arena);
        }
        if let Some((cluster, arrangement)) = self.desired {
            arena.cluster_records[cluster.0].desired_arrangement = arrangement;
        }
        arena.view_mut(self.view).cell_size = self.cell_size;
        self.costs.restore(arena);
    }
}

impl GraphArena {
    /// Full source optimization; the request callback supplies the same
    /// follow-up gap operation used by the independent normalization stage.
    pub(crate) fn source_optimize_clusters(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        mut recover_gap: impl FnMut(
            &mut Self,
            usize,
            Option<Arrangement>,
            Cancellation<'_>,
            &mut WorkGuard<'_>,
        ) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        let containers = self
            .container_rdfs_order(view, None, || Ok::<(), Infallible>(()))
            .unwrap();
        let order = containers
            .into_iter()
            .map(Some)
            .chain([None])
            .flat_map(|container| self.containers(view).get(&container).into_iter().flatten())
            .filter(|&&child| self.node_state[child].is_cluster_vessel)
            .map(|vessel| self.clusters(view)[vessel])
            .collect::<Vec<_>>();
        if order.is_empty() {
            return Ok(false);
        }

        let mut rollback = ClusterRollback::new(self, view);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut changed = false;
            for cluster in order {
                changed |= self.source_optimize_one_cluster(
                    cluster,
                    cancellation,
                    work,
                    &mut rollback,
                    &mut recover_gap,
                )?;
            }
            Ok(changed)
        }));
        match result {
            Ok(Ok(changed)) => Ok(changed),
            Ok(Err(error)) => {
                rollback.restore(self);
                Err(error)
            }
            Err(payload) => {
                rollback.restore(self);
                resume_unwind(payload)
            }
        }
    }

    fn source_optimize_one_cluster(
        &mut self,
        cluster: ClusterId,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        rollback: &mut ClusterRollback,
        recover_gap: &mut impl FnMut(
            &mut Self,
            usize,
            Option<Arrangement>,
            Cancellation<'_>,
            &mut WorkGuard<'_>,
        ) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        work.finish().map_err(WorkError::into_layout_error)?;
        let desired = self.preferred_cluster_arrangement(cluster)?;
        rollback.record_desired(self, cluster, desired);
        let record = &mut self.cluster_records[cluster.0];
        record.desired_arrangement = desired;
        let owner = record.owner.ok_or(Error::InvalidGraph)?;
        let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
        let wants_flip = record.arrangement != desired;
        #[cfg(test)]
        tests::observe_desired(self, cluster);
        let options = PlacementTransactionOptions {
            affect_containers: true,
            ..PlacementTransactionOptions::default()
        };
        let mut transaction = self.begin_placement_transaction(owner, options, work)?;
        let owns_stage_point = rollback.record_transaction(&transaction);

        let mut operations = PlacementOperations::default();
        let mut changed = false;
        if wants_flip {
            let body = &self.ordered_graph.nodes[vessel];
            let size = [body.width, body.height];
            for around_center in [true, false] {
                operations.add(move |_, _, arena, _, _| {
                    arena.apply_cluster_flip(cluster, size, around_center)?;
                    Ok(())
                });
                let result = operations.commit(&mut transaction, self, cancellation, work)?;
                operations.clear();
                if result == PlacementCandidate::Accepted {
                    transaction.update_state(self, work)?;
                    changed = true;
                    break;
                }
            }
            if !changed || self.cluster_records[cluster.0].arrangement != desired {
                return Ok(changed);
            }
        }

        rollback.costs.capture(self, work)?;
        #[cfg(test)]
        tests::observe_before_edge_length(self, cluster);
        let mut best = self
            .source_edge_length(owner, SourceEdgeLengthOptions::POSITIONED, cancellation)
            .map_err(crate::Error::from_cancellation)?;
        #[cfg(test)]
        tests::observe_after_edge_length(self, owner);
        let mut alignment = None;
        for method in [Alignment::Vessel, Alignment::ConnectedNodes] {
            operations.add(move |_, _, arena, _, _| {
                arena.align_source_cluster(cluster, method)?;
                Ok(())
            });
            let trial = operations.commit(&mut transaction, self, cancellation, work)?;
            operations.clear();
            if trial == PlacementCandidate::Accepted {
                let length = self
                    .source_edge_length(owner, SourceEdgeLengthOptions::POSITIONED, cancellation)
                    .map_err(crate::Error::from_cancellation);
                transaction.rollback(self);
                let length = length?;
                if (length - best).abs() >= 0.0001 && length < best {
                    best = length;
                    alignment = Some(method);
                }
            } else {
                transaction.rollback(self);
            }
        }
        let Some(alignment) = alignment else {
            return Ok(changed);
        };
        operations.add(move |_, _, arena, _, _| {
            arena.align_source_cluster(cluster, alignment)?;
            Ok(())
        });
        let result = operations.commit(&mut transaction, self, cancellation, work)?;
        if result == PlacementCandidate::Rejected {
            return Err(Error::InvalidGraph);
        }

        if owns_stage_point {
            transaction = transaction.clone_geometry_context(work)?;
        }
        transaction.update_state(self, work)?;
        transaction.commit(self, cancellation, work, |arena, work| {
            let arrangement = arena.cluster_records[cluster.0].arrangement;
            recover_gap(arena, vessel, arrangement, cancellation, work)?;
            Ok(PlacementCandidate::Accepted)
        })?;
        Ok(true)
    }

    fn align_source_cluster(&mut self, cluster: ClusterId, method: Alignment) -> Result<(), Error> {
        let record = &self.cluster_records[cluster.0];
        let Some(arrangement) = record.arrangement else {
            return Ok(());
        };
        let align_x = arrangement == Arrangement::Row;
        let axis = usize::from(!align_x);
        let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
        let external = self.cluster_external_connected_nodes(cluster)?;
        if external.is_empty() {
            return Ok(());
        }
        let vessel_body = self.node_box(vessel)?.ok_or(Error::InvalidGraph)?;
        match method {
            Alignment::Vessel => {
                let mut sum = [0.0; 2];
                for &node in &external {
                    let area = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
                    let ([x, y], [width, height]) = projection(area);
                    sum[0] += source_mul_add(width, 0.5, x);
                    sum[1] += source_mul_add(height, 0.5, y);
                }
                let count = u32::try_from(external.len()).map_err(|_| Error::WorkLimit)?;
                let average = sum[axis] / f64::from(count);
                let (from, sizes) = projection(vessel_body);
                let difference = source_mul_add(-sizes[axis], 0.5, average) - from[axis];
                let offset = axis_delta(axis, difference.round());
                let position = self.node_state[vessel]
                    .top_left
                    .as_mut()
                    .ok_or(Error::InvalidGraph)?;
                position.x += offset.x;
                position.y += offset.y;
            }
            Alignment::ConnectedNodes => {
                for node in external {
                    if self.ordered_graph.nodes[node].fixed_top_left.is_some() {
                        continue;
                    }
                    let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
                    let (from, sizes) = projection(body);
                    let (vessel_from, vessel_sizes) = projection(vessel_body);
                    if from[axis] + sizes[axis] < vessel_from[axis]
                        || vessel_from[axis] + vessel_sizes[axis] < from[axis]
                    {
                        continue;
                    }
                    let vessel_center = source_mul_add(vessel_sizes[axis], 0.5, vessel_from[axis]);
                    let offset = source_mul_add(-sizes[axis], 0.5, vessel_center - from[axis]);
                    self.move_node_with_children(node, axis_delta(axis, offset.round()))?;
                }
            }
        }
        Ok(())
    }
}

fn projection(body: Box) -> ([f64; 2], [f64; 2]) {
    ([body.x, body.y], [body.width, body.height])
}

fn axis_delta(axis: usize, offset: f64) -> Point {
    if axis == 0 {
        Point { x: offset, y: 0.0 }
    } else {
        Point { x: 0.0, y: offset }
    }
}

#[cfg(test)]
mod tests;
