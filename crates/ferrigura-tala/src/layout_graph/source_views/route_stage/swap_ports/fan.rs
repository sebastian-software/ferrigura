// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/fan_ports.go.

use super::{Error, GraphArena, Point, PortSide, RouteEndpoint, SourceRouteGuard, stable_sort};

impl GraphArena {
    pub(super) fn order_source_fan_ports(
        &mut self,
        node: usize,
        side: PortSide,
        ends: &mut [RouteEndpoint],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let state = &self.node_state[node];
        let Some(hierarchy) = state.hierarchy else {
            return Ok(false);
        };
        let view = state.graph.ok_or(Error::InvalidGraph)?;
        let incident = &self.ordered_graph.nodes[node].incident_edges;
        let graph = self.view(view);
        if ends.len() < 2
            || graph.edges.len() != incident.len()
            || graph.nodes.len() != incident.len() + 1
        {
            return Ok(false);
        }
        work.add((incident.len() + ends.len()) as u64)?;
        let extent = |node: usize| {
            let body = &self.ordered_graph.nodes[node];
            if side.vertical() {
                body.width
            } else {
                body.height
            }
        };
        let origin = state.top_left.ok_or(Error::InvalidGraph)?;
        let low = side.parallel(origin);
        let high = low + extent(node);
        let input_arrow = self.port_arrowhead(self.port_end(incident[0], node));
        let mut positive = false;
        for (index, &edge) in incident.iter().enumerate() {
            let record = &self.ordered_graph.edges[edge];
            let endpoint = self.port_end(edge, node);
            let leaf = if endpoint.reverse {
                record.from
            } else {
                record.to
            };
            let endpoint_labels = self.edge_endpoint_labels.get(&edge).is_some_and(|labels| {
                labels.size.iter().any(Option::is_some) || labels.text_bytes != [0, 0]
            });
            if self.ordered_graph.nodes[leaf].incident_edges.len() != 1
                || self.node_state[leaf].hierarchy != Some(hierarchy)
                || record.is_curve
                || self
                    .route_columns(edge)
                    .into_iter()
                    .any(|column| column.is_some())
                || record.label.is_some()
                || endpoint_labels
                || self.port_arrowhead(endpoint) != input_arrow
            {
                return Ok(false);
            }
            let leaf_origin = self.node_state[leaf].top_left.ok_or(Error::InvalidGraph)?;
            let along = side.parallel(leaf_origin);
            let ahead = along > high;
            let behind = along + extent(leaf) < low;
            if !(ahead || behind) || index > 0 && ahead != positive {
                return Ok(false);
            }
            positive = ahead;
        }

        let normal = |point: Point| if side.vertical() { point.y } else { point.x };
        let mut face = None;
        let mut ports = Vec::with_capacity(ends.len());
        for &endpoint in ends.iter() {
            if self.port_path(endpoint.edge).len() != 3 {
                return Ok(false);
            }
            let [port, bend, end] = self.port_points(endpoint);
            let along = side.parallel(port);
            if face.is_some_and(|face| normal(port) != face)
                || side.parallel(bend) != along
                || (side.parallel(end) > along) != positive
                || side.parallel(end) == along
                || normal(end) != normal(bend)
            {
                return Ok(false);
            }
            ports.push(along);
            face = Some(normal(port));
        }
        let distance = |endpoint| {
            let [p, bend, _] = self.port_points(endpoint);
            (bend.x - p.x).abs() + (bend.y - p.y).abs()
        };
        stable_sort(
            ends,
            |a, b| {
                if positive {
                    distance(a) > distance(b)
                } else {
                    distance(a) < distance(b)
                }
            },
            work,
        )?;
        let mut changed = false;
        for (&end, slot) in ends.iter().zip(ports) {
            let [port, bend, _] = self.port_points(end);
            let shifted = side.parallel(port) != slot;
            changed |= shifted;
            self.set_port_pair(
                end,
                [
                    side.with_parallel(port, slot),
                    side.with_parallel(bend, slot),
                ],
            );
            #[cfg(test)]
            if shifted {
                work.notify_route_write(end.edge);
            }
        }
        Ok(changed)
    }
}
