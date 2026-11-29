// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/flow_continuity.go.

use super::{EdgeCost, EndpointId, IncidentEdge, measured_center};
use crate::{NodeGeometry, Point};

const MAX_INCIDENT: usize = 8;
const INCOMING: u8 = 1;
const OUTGOING: u8 = 2;

#[derive(Clone, Copy)]
struct Ray {
    peer: EndpointId,
    directions: u8,
    x: f64,
    y: f64,
}

impl EdgeCost {
    pub(super) fn flow_continuity(&self, node: usize, nodes: &[NodeGeometry]) -> f64 {
        let incident = &self.adjacency[node];
        if !(2..=MAX_INCIDENT).contains(&incident.len())
            || self.herd_fence(node).is_some()
            || self
                .frames
                .as_ref()
                .is_some_and(|frames| frames.contains_frame(node))
        {
            return 0.0;
        }
        let origin = measured_center(&nodes[node]);
        let mut rays = [Ray {
            peer: EndpointId::Slot(0),
            directions: 0,
            x: 0.0,
            y: 0.0,
        }; MAX_INCIDENT];
        let mut ray_count = 0;
        for (slot, &edge) in incident.iter().enumerate() {
            if !edge.directed
                || node == edge.neighbor
                || self.table_ports.connection(edge.index).is_some()
            {
                continue;
            }
            let Some((peer, p)) = self.flow_peer(node, slot, edge, nodes) else {
                continue;
            };
            let direction = if edge.outgoing { OUTGOING } else { INCOMING };
            if let Some(ray) = rays[..ray_count].iter_mut().find(|ray| ray.peer == peer) {
                ray.directions |= direction;
                continue;
            }
            let x = p.x - origin.x;
            let y = p.y - origin.y;
            // Use the same scaled hypotenuse as the pinned Go implementation.
            let largest = x.abs().max(y.abs());
            if largest == 0.0 {
                continue;
            }
            let ratio = x.abs().min(y.abs()) / largest;
            let length = largest * (1.0 + ratio * ratio).sqrt();
            rays[ray_count] = Ray {
                peer,
                directions: direction,
                x: x / length,
                y: y / length,
            };
            ray_count += 1;
        }
        let mut spine = f64::INFINITY;
        let mut branch_sum = 0.0;
        let mut branches = 0;
        let rays = &rays[..ray_count];
        for (i, a) in rays.iter().enumerate() {
            for b in &rays[i + 1..] {
                let dot = (a.x * b.x + a.y * b.y).clamp(-1.0, 1.0);
                if a.directions & INCOMING != 0 && b.directions & OUTGOING != 0
                    || a.directions & OUTGOING != 0 && b.directions & INCOMING != 0
                {
                    spine = spine.min(1.0 + dot);
                }
                if a.directions & b.directions != 0 {
                    branch_sum += (2.0 * dot - 1.0).max(0.0);
                    branches += 1;
                }
            }
        }
        let mut cost = if spine == f64::INFINITY { 0.0 } else { spine };
        if branches > 0 {
            cost += branch_sum / f64::from(branches);
        }
        self.turn_cost * cost
    }

    fn flow_peer(
        &self,
        node: usize,
        slot: usize,
        edge: IncidentEdge,
        positions: &[NodeGeometry],
    ) -> Option<(EndpointId, Point)> {
        if let Some(link) = self.clusters.get(edge.index).copied().flatten() {
            // A collapsed member has no raw container. Nodes in a local
            // scope retain their enclosing container even in its flat projection.
            if link.vessel == node
                || self.scoped_container
                || self
                    .frames
                    .as_ref()
                    .is_some_and(|frames| frames.parent(node).is_some())
            {
                return None;
            }
            let vessel = &positions[link.vessel];
            return Some((
                EndpointId::Entity(link.member),
                Point {
                    x: vessel.x + link.member_offset.x + link.member_width / 2.0,
                    y: vessel.y + link.member_offset.y + link.member_height / 2.0,
                },
            ));
        }
        if let Some(frames) = &self.frames {
            let (id, p) = frames.flow_peer(node, slot, positions)?;
            return Some((EndpointId::Entity(id), p));
        }
        Some((
            EndpointId::Slot(edge.neighbor),
            measured_center(&positions[edge.neighbor]),
        ))
    }
}
