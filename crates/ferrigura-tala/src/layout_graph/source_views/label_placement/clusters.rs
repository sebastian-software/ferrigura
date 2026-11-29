// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{placement,guard}.go.

use super::*;
use crate::labeling::{ClusterEndpoint, ClusterSearch};
use crate::layout_graph::geometry::{go_max, go_min};
use crate::layout_graph::source_views::{MAX_ICON_SIZE, decorations::outside_position};
use crate::node_shape::D2ShapeKind;
use crate::route_output::Anchor;

impl LabelPlacement<'_> {
    pub(super) fn cluster_search(
        &self,
        slot: usize,
        edge_order: &[usize],
        prefer_cluster: bool,
        work: &mut LabelWork<'_>,
    ) -> Result<Option<ClusterSearch>, Error> {
        let edge = &self.arena.ordered_graph.edges[slot];
        let states = &self.arena.node_state;
        let (cluster, endpoint, member, adjacent) = if let Some(id) = states[edge.from].cluster {
            (id, ClusterEndpoint::Source, edge.from, edge.to)
        } else if let Some(id) = states[edge.to].cluster {
            (id, ClusterEndpoint::Target, edge.to, edge.from)
        } else {
            return Ok(None);
        };
        let members = &self.arena.cluster_records[cluster.0].nodes;
        let preference = if prefer_cluster
            && self.cluster_path_shared(slot, members, adjacent, endpoint, work)?
        {
            Some(self.cluster_preference(members, member, adjacent, endpoint, work)?)
        } else {
            None
        };
        let weighted_routes = edge_order
            .iter()
            .enumerate()
            .filter_map(|(index, &other)| {
                let edge = &self.arena.ordered_graph.edges[other];
                let end = match endpoint {
                    ClusterEndpoint::Source => edge.from,
                    ClusterEndpoint::Target => edge.to,
                };
                (slot != other && states[end].cluster == Some(cluster)).then_some(index)
            })
            .collect();
        Ok(Some(ClusterSearch {
            endpoint,
            preference,
            weighted_routes,
        }))
    }

    fn cluster_path_shared(
        &self,
        slot: usize,
        members: &[usize],
        adjacent: usize,
        endpoint: ClusterEndpoint,
        work: &mut LabelWork<'_>,
    ) -> Result<bool, Error> {
        work.add(1)?;
        let terminal = endpoint.opposite();
        let points = self.route(slot);
        let first = terminal.segment(points);
        for &member in members {
            work.add(1)?;
            for &other in &self.arena.ordered_graph.nodes[member].incident_edges {
                work.add(1)?;
                let edge = &self.arena.ordered_graph.edges[other];
                let peer = if edge.from == member {
                    edge.to
                } else {
                    edge.from
                };
                if other == slot || peer != adjacent {
                    continue;
                }
                let points = self.route(other);
                if points.len() < 2 {
                    return Err(Error::InvalidGraph);
                }
                if crate::labeling::cluster_intervals_overlap(first, terminal.segment(points)) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn cluster_preference(
        &self,
        members: &[usize],
        member: usize,
        adjacent: usize,
        endpoint: ClusterEndpoint,
        work: &mut LabelWork<'_>,
    ) -> Result<Anchor, Error> {
        let cluster = self.cluster_label_bounds(members, work)?;
        let adjacent = self.arena.node_box(adjacent)?.ok_or(Error::InvalidGraph)?;
        let first_on_top = if adjacent.right() < cluster.x
            && adjacent.y <= cluster.bottom()
            && cluster.y <= adjacent.bottom()
            || cluster.bottom() < adjacent.y
                && adjacent.x <= cluster.right()
                && cluster.x <= adjacent.right()
        {
            Some(matches!(endpoint, ClusterEndpoint::Target))
        } else if cluster.right() < adjacent.x
            && adjacent.y <= cluster.bottom()
            && cluster.y <= adjacent.bottom()
            || adjacent.bottom() < cluster.y
                && adjacent.x <= cluster.right()
                && cluster.x <= adjacent.right()
        {
            Some(matches!(endpoint, ClusterEndpoint::Source))
        } else {
            None
        };
        let mut ordinal = None;
        for (index, &candidate) in members.iter().enumerate() {
            work.add(1)?;
            if candidate == member {
                ordinal = Some(index);
                break;
            }
        }
        let midpoint = members.len().saturating_sub(1);
        Ok(match first_on_top {
            Some(_) if ordinal.is_some_and(|index| 2 * index == midpoint) => Anchor::UnlockedMiddle,
            Some(first) if ordinal.is_none_or(|index| 2 * index < midpoint) == first => {
                Anchor::UnlockedTop
            }
            Some(_) => Anchor::UnlockedBottom,
            None => Anchor::UnlockedMiddle,
        })
    }

    fn cluster_label_bounds(
        &self,
        members: &[usize],
        work: &mut LabelWork<'_>,
    ) -> Result<Box, Error> {
        let mut bounds = if members.is_empty() {
            [
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::INFINITY,
            ]
        } else {
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ]
        };
        for &member in members {
            let host = self.arena.source_label_host(member)?;
            work.add(1)?;
            let node = &self.arena.ordered_graph.nodes[member];
            let state = &self.arena.node_state[member];
            let mut edges = [
                host.outer.x,
                host.outer.y,
                host.outer.right().round(),
                host.outer.bottom().round(),
            ];
            if node.packing_decoration.is_3d {
                edges[1] -= if self.arena.source_shape_kind(member) == D2ShapeKind::Hexagon {
                    7.0
                } else {
                    15.0
                };
                edges[2] += 15.0;
            } else if node.packing_decoration.is_multiple {
                edges[1] -= 10.0;
                edges[2] += 10.0;
            }
            let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
            edges[0] -= left;
            edges[1] -= top;
            edges[2] += right;
            edges[3] += bottom;
            if let Some(label) = &node.label
                && let Some(position) = self
                    .arena
                    .label_position(member)
                    .filter(|&code| outside_position(code))
            {
                let text = host.caption_box(position, [label.width, label.height]);
                for (side, (coordinate, edge)) in [text.x, text.y, text.right(), text.bottom()]
                    .into_iter()
                    .zip(&mut edges)
                    .enumerate()
                {
                    let start = side < 2;
                    let protrudes = if start {
                        coordinate < *edge
                    } else {
                        coordinate > *edge
                    };
                    if protrudes {
                        let padding =
                            if self.cluster_boundary(member, host.outer, side, members, work)? {
                                PADDING
                            } else {
                                2.0 * PADDING
                            };
                        *edge = if start {
                            (coordinate - padding).floor()
                        } else {
                            (coordinate + padding).ceil()
                        };
                    }
                }
            }
            if let Some(position) = self
                .arena
                .icon_position(member)
                .filter(|&code| outside_position(code))
                && self.arena.source_shape_kind(member) != D2ShapeKind::Image
            {
                let only_child = node.packing_decoration.icon_position_fixed
                    && state.graph.is_some_and(|view| {
                        self.arena
                            .containers(view)
                            .get(&self.arena.owning_container(member))
                            .is_some_and(|children| children.len() == 1)
                    });
                let icon_size = if only_child {
                    host.icon_box(position).width.ceil()
                } else {
                    MAX_ICON_SIZE
                };
                let icon = host.caption_box(position, [icon_size; 2]);
                edges[0] = go_min(edges[0], (icon.x - 2.0 * PADDING).floor());
                edges[1] = go_min(edges[1], (icon.y - 2.0 * PADDING).floor());
                edges[2] = go_max(edges[2], (icon.right() + 2.0 * PADDING).ceil());
                edges[3] = go_max(edges[3], (icon.bottom() + 2.0 * PADDING).ceil());
            }
            bounds = [
                go_min(bounds[0], edges[0]),
                go_min(bounds[1], edges[1]),
                go_max(bounds[2], edges[2]),
                go_max(bounds[3], edges[3]),
            ];
        }
        Ok(Box {
            x: bounds[0],
            y: bounds[1],
            width: bounds[2] - bounds[0],
            height: bounds[3] - bounds[1],
        })
    }

    fn cluster_boundary(
        &self,
        node: usize,
        body: Box,
        side: usize,
        members: &[usize],
        work: &mut LabelWork<'_>,
    ) -> Result<bool, Error> {
        for &member in members {
            work.add(1)?;
            if member == node || self.arena.node_state[member].top_left.is_none() {
                continue;
            }
            let other = self.arena.source_label_host(member)?.outer;
            let protrudes = match side {
                0 => other.x < body.x,
                1 => other.y < body.y,
                2 => other.right() > body.right(),
                _ => other.bottom() > body.bottom(),
            };
            if protrudes {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
