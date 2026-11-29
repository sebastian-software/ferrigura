// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node,cluster,sequence}.go.

use super::{ClusterId, GraphArena, ViewId, cluster_optimization::source_mul_add};
use crate::layout_graph::{
    geometry::go_max,
    leaf_clusters::Arrangement,
    source_sequences::{SequenceGeometry, StepBody},
};
use crate::{Error, Point};

impl GraphArena {
    pub(crate) fn sync_nested_geometry(&mut self, view: ViewId) -> Result<(), Error> {
        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            self.position_container_children(node, true)?;
            if self.node_state[node].is_cluster_vessel {
                self.sync_nested_cluster(view, node)?;
            }
            self.sync_sequence_geometry(view, node)?;
        }
        Ok(())
    }

    pub(super) fn sync_transaction_groups(&mut self, view: ViewId) -> Result<(), Error> {
        self.sync_source_clusters(view)?;
        self.sync_source_sequences(view)
    }

    pub(super) fn sync_source_clusters(&mut self, view: ViewId) -> Result<(), Error> {
        if !self.clusters(view).is_empty() {
            for index in 0..self.view(view).nodes.len() {
                for node in self.nested_postorder(self.view(view).nodes[index]) {
                    if self.node_state[node].is_cluster_vessel {
                        let cluster = *self.clusters(view).get(&node).ok_or(Error::InvalidGraph)?;
                        self.sync_cluster_geometry(cluster)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn sync_source_sequences(&mut self, view: ViewId) -> Result<(), Error> {
        if !self.sequences(view).is_empty() {
            for index in 0..self.view(view).nodes.len() {
                for node in self.nested_postorder(self.view(view).nodes[index]) {
                    self.sync_sequence_geometry(view, node)?;
                }
            }
        }
        Ok(())
    }

    fn sync_sequence_geometry(&mut self, view: ViewId, node: usize) -> Result<(), Error> {
        if let Some(&sequence) = self.sequences(view).get(&node) {
            let mut vessel = SequenceGeometry {
                top_left: self.node_state[node].top_left,
                width: 0.0,
                height: 0.0,
            };
            let members = &self.sequence_records[sequence.0].nodes;
            let mut steps = members
                .iter()
                .map(|&slot| {
                    let body = &self.ordered_graph.nodes[slot];
                    StepBody {
                        top_left: self.node_state[slot].top_left,
                        width: body.width,
                        height: body.height,
                        desired_width: body.desired_width,
                    }
                })
                .collect::<Vec<_>>();
            vessel.sync(&mut steps);
            self.ordered_graph.nodes[node].width = vessel.width;
            self.ordered_graph.nodes[node].height = vessel.height;
            for (&slot, step) in members.iter().zip(steps) {
                let state = &mut self.node_state[slot];
                state.top_left = step.top_left;
                // Source assigns a new Point to every positioned sequence step.
                if vessel.top_left.is_some() {
                    state.position_identity = state.position_identity.wrapping_add(1);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn position_container_children(
        &mut self,
        node: usize,
        with_padding: bool,
    ) -> Result<(), Error> {
        if !self.node_state[node].is_container {
            return Ok(());
        }
        let owner = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let children = self
            .containers(owner)
            .get(&Some(node))
            .map_or(&[][..], Vec::as_slice);
        if children.is_empty() {
            return Ok(());
        }
        let padding = if with_padding {
            self.container_padding(owner, Some(node), false)
        } else {
            [0.0; 4]
        };
        let [min, max] = self.frame_fit_bounds(node, children)?;
        let body = &self.ordered_graph.nodes[node];
        let origin = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let inside = self.source_shape_kind(node).inside_placement(
            origin,
            [body.width, body.height],
            [max.x - min.x, max.y - min.y],
            padding,
        );
        let delta = Point {
            x: inside.x - min.x,
            y: inside.y - min.y,
        };
        for index in 0..children.len() {
            let child = self.containers(owner)[&Some(node)][index];
            self.move_node_with_children(child, delta)?;
        }
        Ok(())
    }

    fn sync_nested_cluster(&mut self, view: ViewId, vessel: usize) -> Result<(), Error> {
        let cluster = *self
            .clusters(view)
            .get(&vessel)
            .ok_or(Error::InvalidGraph)?;
        self.sync_cluster_geometry(cluster)?;
        let count = self.cluster_records[cluster.0].nodes.len();
        for index in 0..count {
            let node = self.cluster_records[cluster.0].nodes[index];
            if self.node_state[node].is_container {
                let [top, _, _, left] = self.container_padding(view, Some(node), true);
                if let Some(children) = self.containers(view).get(&Some(node)) {
                    for index in 0..children.len() {
                        let child = self.containers(view)[&Some(node)][index];
                        self.move_node_with_children(child, Point { x: left, y: top })?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Updates a cluster vessel and its visual members in source order.
    pub(crate) fn sync_cluster_geometry(&mut self, cluster: ClusterId) -> Result<(), Error> {
        self.resize_cluster_geometry(cluster)?;
        self.arrange_cluster_geometry(cluster)
    }

    pub(crate) fn resize_cluster_geometry(&mut self, id: ClusterId) -> Result<(), Error> {
        let cluster = &self.cluster_records[id.0];
        let vessel = cluster.vessel.ok_or(Error::InvalidGraph)?;
        let size = cluster.nodes.iter().fold([0.0, 0.0], |[w, h], &node| {
            let member = &self.ordered_graph.nodes[node];
            [go_max(w, member.width), go_max(h, member.height)]
        });
        if !cluster.fixed_size {
            for &node in &cluster.nodes {
                let body = &mut self.ordered_graph.nodes[node];
                [body.width, body.height] = size;
            }
        }
        if let Some(arrangement) = cluster.arrangement {
            let [width, height] =
                cluster_dimensions(arrangement, size, cluster.nodes.len(), cluster.padding)?;
            let body = &mut self.ordered_graph.nodes[vessel];
            body.width = width;
            body.height = height;
        }
        Ok(())
    }

    pub(crate) fn arrange_cluster_geometry(&mut self, id: ClusterId) -> Result<(), Error> {
        let cluster = &self.cluster_records[id.0];
        let vessel = cluster.vessel.ok_or(Error::InvalidGraph)?;
        let Some((arrangement, origin)) = cluster.arrangement.zip(self.node_state[vessel].top_left)
        else {
            return Ok(());
        };
        let body = &self.ordered_graph.nodes[vessel];
        let padding = cluster.padding;
        let (mut position, center) = match arrangement {
            Arrangement::Row => (origin.x, source_mul_add(body.height, 0.5, origin.y)),
            Arrangement::Column => (origin.y, source_mul_add(body.width, 0.5, origin.x)),
        };
        for index in 0..cluster.nodes.len() {
            let node = self.cluster_records[id.0].nodes[index];
            let member = &self.ordered_graph.nodes[node];
            let (width, height) = (member.width, member.height);
            if let Some(previous) = self.node_state[node].top_left {
                let delta = match arrangement {
                    Arrangement::Row => Point {
                        x: position - previous.x,
                        y: (center - source_mul_add(height, 0.5, previous.y)).round(),
                    },
                    Arrangement::Column => Point {
                        x: (center - source_mul_add(width, 0.5, previous.x)).round(),
                        y: position - previous.y,
                    },
                };
                self.move_node_with_children(node, delta)?;
            } else {
                self.node_state[node].top_left = Some(match arrangement {
                    Arrangement::Row => Point {
                        x: position,
                        y: source_mul_add(-height, 0.5, center).round(),
                    },
                    Arrangement::Column => Point {
                        x: source_mul_add(-width, 0.5, center).round(),
                        y: position,
                    },
                });
                self.position_container_children(node, false)?;
            }
            position += match arrangement {
                Arrangement::Row => width + padding,
                Arrangement::Column => height + padding,
            };
        }
        Ok(())
    }
}

pub(super) fn cluster_dimensions(
    arrangement: Arrangement,
    [width, height]: [f64; 2],
    count: usize,
    padding: f64,
) -> Result<[f64; 2], Error> {
    let count = f64::from(u32::try_from(count).map_err(|_| Error::WorkLimit)?);
    Ok(match arrangement {
        Arrangement::Row => [source_mul_add(padding, count - 1.0, width * count), height],
        Arrangement::Column => [width, source_mul_add(padding, count - 1.0, height * count)],
    })
}

#[cfg(test)]
#[path = "sequence_sync_tests.rs"]
mod sequence_sync_tests;
