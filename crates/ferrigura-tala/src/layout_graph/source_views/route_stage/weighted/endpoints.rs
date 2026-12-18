// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_edge_router,route_search_guard}.go.

use std::collections::HashSet;

use super::{
    BASICALLY_INFINITY, Box, Error, Orientation, Point, RouteScan, RouteWork, WeightedHistory,
    WeightedRouter, point_key,
};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::Arrangement;
use crate::node_shape::D2ShapeKind;

pub(super) struct RouteEndpoints {
    pub(super) owners: [usize; 2],
    pub(super) centers: [usize; 2],
    pub(super) parents: [Option<usize>; 2],
    pub(super) bodies: [Box; 2],
    pub(super) overlap: bool,
    pub(super) share_ancestry: bool,
    pub(super) clusters: [HashSet<usize>; 2],
    pub(super) facing: [FastHashSet<PointKey>; 2],
    pub(super) prefer_facing: bool,
    pub(super) blocked: [FastHashSet<PointKey>; 2],
    pub(super) allow_sharing: [bool; 2],
    pub(super) sharing_cost: f64,
    pub(super) duplicate_ports: [FastHashSet<PointKey>; 2],
    pub(super) shared_ports: [FastHashSet<PointKey>; 2],
    pub(super) symmetrical: FastHashSet<usize>,
    pub(super) arrow_labels: [bool; 2],
    pub(super) non_ancestors: Vec<usize>,
    pub(super) directed: bool,
    pub(super) even_cluster: bool,
}

type PointKey = (u64, u64);

impl RouteEndpoints {
    pub(super) fn new(
        router: &WeightedRouter<'_>,
        edge: usize,
        owners: [usize; 2],
        centers: [usize; 2],
        columns: [Option<usize>; 2],
        history: &impl WeightedHistory,
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<Self, Error> {
        let arena = router.arena;
        let [first, second] = owners.map(|node| body(router, node));
        let bodies = [first?, second?];
        let arrow_labels = [0, 1].map(|side| {
            arena
                .edge_endpoint_labels
                .get(&edge)
                .is_some_and(|label| label.size[side].is_some() || label.text_bytes[side] != 0)
                || arena
                    .edge_route_metadata
                    .get(&edge)
                    .is_some_and(|label| label.endpoint_text[side].is_some())
        });
        let non_ancestors = if arrow_labels.into_iter().any(|has| has) {
            arena.source_route_caption_nodes(router.view, owners, work)?
        } else {
            Vec::new()
        };
        let parents = owners.map(|owner| arena.ordered_graph.nodes[owner].parent);
        let below = router.descends(Some(owners[0]), owners[1], work)?;
        let above = router.descends(Some(owners[1]), owners[0], work)?;
        let share_ancestry = below || above;
        let mut clusters = arena.line_cluster_members(router.view, owners, work)?;
        let mut undesirable = false;
        for side in 0..2 {
            if let Some(id) = arena.node_state[owners[side]].cluster {
                let cluster = &arena.cluster_records[id.0];
                let extent = if let Some(vessel) = cluster
                    .vessel
                    .filter(|&node| arena.node_state[node].graph.is_some())
                {
                    body(router, vessel)?
                } else {
                    let first = *cluster.nodes.first().ok_or(Error::InvalidGraph)?;
                    let last = *cluster.nodes.last().ok_or(Error::InvalidGraph)?;
                    let [first, last] = [body(router, first)?, body(router, last)?];
                    Box {
                        x: first.x,
                        y: first.y,
                        width: last.right() - first.x,
                        height: last.bottom() - first.y,
                    }
                };
                undesirable |= match Orientation::between_boxes(extent, bodies[1 - side]) {
                    Orientation::Top | Orientation::Bottom => {
                        cluster.arrangement != Some(Arrangement::Row)
                    }
                    Orientation::Left | Orientation::Right => {
                        cluster.arrangement != Some(Arrangement::Column)
                    }
                    _ => true,
                };
                if undesirable {
                    break;
                }
            }
        }
        let prefer_facing = clusters.iter().any(|group| !group.is_empty()) && !undesirable;
        let orientations = [
            Orientation::between_boxes(bodies[1], bodies[0]),
            Orientation::between_boxes(bodies[0], bodies[1]),
        ];
        let overlap = orientations.contains(&Orientation::Overlap);
        let mut allow_sharing = [prefer_facing; 2];
        let port_rows =
            owners.map(|owner| router.ovg.ports.get(&owner).map_or(&[][..], Vec::as_slice));
        let [first, second] =
            [0, 1].map(|side| PortInventory::new(router, owners[side], bodies[side]));
        let inventory = [first?, second?];
        let mut facing = [FastHashSet::default(), FastHashSet::default()];
        if prefer_facing {
            for side in 0..2 {
                for point in inventory[side].facing(orientations[side]) {
                    RouteScan::step(work)?;
                    facing[side].insert(point_key(point));
                }
            }
        }
        let mut blocked = [FastHashSet::default(), FastHashSet::default()];
        let mut sharing_cost = BASICALLY_INFINITY;
        if columns == [None, None] {
            work.reserve_product(port_rows[0].len() as u64, port_rows[1].len() as u64)?;
            if !share_ancestry {
                let first_keys: FastHashSet<_> =
                    inventory[0].points.iter().copied().map(point_key).collect();
                let mut overlap = FastHashSet::default();
                for &point in &inventory[1].points {
                    let key = point_key(point);
                    if first_keys.contains(&key) {
                        overlap.insert(key);
                    }
                }
                if !overlap.is_empty() {
                    blocked = [overlap.clone(), overlap];
                }
            }
        } else {
            let mut allowed = [FastHashSet::default(), FastHashSet::default()];
            // tablePorts derives both lists before the router constrains either endpoint.
            for side in 0..2 {
                if let Some(column) = columns[side] {
                    let incident = &arena.ordered_graph.nodes[owners[side]].incident_edges;
                    for axis in [3, 1] {
                        RouteScan::add(work, incident.len() + 1)?;
                        let index = inventory[side]
                            .nth_on_side(axis, column)
                            .ok_or(Error::InvalidGraph)?;
                        let port = *port_rows[side].get(index).ok_or(Error::InvalidGraph)?;
                        allowed[side].insert(port);
                    }
                }
            }
            if columns.into_iter().all(|column| column.is_some()) {
                sharing_cost /= 10.0;
            }
            for side in 0..2 {
                if columns[side].is_some() {
                    allow_sharing[side] = true;
                    for &port in port_rows[side] {
                        RouteScan::step(work)?;
                        if !allowed[side].contains(&port) {
                            blocked[side].insert(point_key(router.vertex_point(port)));
                        }
                    }
                }
            }
            for side in 0..2 {
                if columns[side].is_some() {
                    let other = owners[1 - side];
                    for &incident in &arena.ordered_graph.nodes[other].incident_edges {
                        RouteScan::step(work)?;
                        let record = &arena.ordered_graph.edges[incident];
                        clusters[side].insert(if record.from == other {
                            record.to
                        } else {
                            record.from
                        });
                    }
                }
            }
        }
        let mut used = [FastHashSet::default(), FastHashSet::default()];
        let mut duplicate_ports = [FastHashSet::default(), FastHashSet::default()];
        let mut shared_ports = [FastHashSet::default(), FastHashSet::default()];
        for center in centers {
            RouteScan::step(work)?;
            for &route in history.routes_at(center) {
                RouteScan::step(work)?;
                let route = history.route(route);
                let peer = &arena.ordered_graph.edges[route.edge];
                let ends = [peer.from, peer.to];
                if !ends.into_iter().any(|node| owners.contains(&node)) {
                    continue;
                }
                for side in 0..2 {
                    if ends == owners {
                        duplicate_ports[side].insert(point_key(route.ports[side]));
                    }
                    if !undesirable
                        && ends[side] == owners[side]
                        && clusters[1 - side].contains(&ends[1 - side])
                    {
                        shared_ports[side].insert(point_key(route.ports[side]));
                    }
                }
                for &vertex in route.vertices {
                    RouteScan::step(work)?;
                    for side in 0..2 {
                        for &port in port_rows[side] {
                            RouteScan::step(work)?;
                            if vertex == Some(port) {
                                used[side].insert(point_key(router.vertex_point(port)));
                                break;
                            }
                        }
                    }
                }
            }
        }
        RouteScan::check(work)?;
        RouteScan::add(work, port_rows[0].len() + port_rows[1].len())?;
        let mut symmetrical = FastHashSet::default();
        for side in 0..2 {
            if used[side].is_empty() {
                RouteScan::steps(work, port_rows[side].len())?;
                continue;
            }
            for &port in port_rows[side] {
                RouteScan::step(work)?;
                if let Some(mirror) =
                    inventory[side].mirror_of(point_key(router.vertex_point(port)))
                    && used[side].contains(&mirror)
                {
                    symmetrical.insert(port);
                }
            }
        }
        RouteScan::check(work)?;
        let [a, b] = arena
            .source_line_arrowheads(edge)
            .map(|arrow| !matches!(arrow, "" | "none"));
        let even_cluster = arena.node_state[owners[0]].cluster.is_some_and(|id| {
            let cluster = &arena.cluster_records[id.0];
            cluster.arrangement == cluster.desired_arrangement
                && cluster.nodes.len().is_multiple_of(2)
        });
        Ok(Self {
            owners,
            centers,
            parents,
            bodies,
            overlap,
            share_ancestry,
            clusters,
            facing,
            prefer_facing,
            blocked,
            allow_sharing,
            sharing_cost,
            duplicate_ports,
            shared_ports,
            symmetrical,
            arrow_labels,
            non_ancestors,
            directed: a != b,
            even_cluster,
        })
    }
}

struct PortInventory {
    points: Vec<Point>,
    lengths: [usize; 4],
    shape: D2ShapeKind,
    columns: u16,
}

impl PortInventory {
    fn new(router: &WeightedRouter<'_>, owner: usize, body: Box) -> Result<Self, Error> {
        let arena = router.arena;
        let shape = arena.source_shape_kind(owner);
        let columns = if shape == D2ShapeKind::Table {
            u16::try_from(arena.node_state[owner].table_columns).map_err(|_| Error::WorkLimit)?
        } else {
            0
        };
        let (groups, _) = shape.source_snap_ports(body.width, body.height, columns);
        let mut lengths = [0; 4];
        let mut points = Vec::new();
        for (index, group) in groups.into_iter().enumerate() {
            for [x, y] in group.values() {
                lengths[index] += 1;
                points.push(Point {
                    x: body.x + (body.width * x).round(),
                    y: body.y + (body.height * y).round(),
                });
            }
        }
        Ok(Self {
            points,
            lengths,
            shape,
            columns,
        })
    }

    fn facing(&self, orientation: Orientation) -> impl Iterator<Item = Point> {
        use Orientation::*;
        let sides: &[usize] = match orientation {
            TopLeft => &[0, 1],
            TopRight => &[0, 3],
            BottomLeft => &[2, 1],
            BottomRight => &[2, 3],
            Top => &[0],
            Left => &[1],
            Bottom => &[2],
            Right => &[3],
            Overlap => &[],
        };
        sides.iter().flat_map(|&side| {
            let first = self.lengths[..side].iter().sum::<usize>();
            self.points[first..first + self.lengths[side]]
                .iter()
                .copied()
        })
    }

    fn nth_on_side(&self, side: usize, index: usize) -> Option<usize> {
        (index < self.lengths[side]).then(|| self.lengths[..side].iter().sum::<usize>() + index)
    }

    fn mirror_of(&self, key: PointKey) -> Option<PointKey> {
        use D2ShapeKind::*;
        let opposite: &[[usize; 2]] = match self.shape {
            Table if self.columns != 0 => &[],
            Table => &[[1, 5], [3, 7]],
            Step => &[[1, 7], [4, 9]],
            Diamond => &[[0, 2], [1, 3]],
            Package => &[[4, 10]],
            Callout => &[[4, 11]],
            Cloud => &[[3, 8]],
            Person => &[[1, 6], [3, 8]],
            C4Person => &[[1, 6], [3, 8]],
            _ => &[[1, 7], [4, 10]],
        };
        let mut found = None;
        for &[a, b] in opposite {
            let [ka, kb] = [a, b].map(|index| point_key(self.points[index]));
            if ka == key {
                found = Some(kb);
            }
            if kb == key {
                found = Some(ka);
            }
        }
        found
    }
}

pub(super) fn fixed_overlaps(
    router: &WeightedRouter<'_>,
    work: &mut RouteWork<'_, '_, '_, '_>,
) -> Result<FastHashSet<usize>, Error> {
    let nodes = &router.arena.view(router.view).nodes;
    let mut fixed = Vec::with_capacity(nodes.len() / 4);
    for &node in nodes {
        RouteScan::step(work)?;
        if has_fixed_ancestor(router, node, work)? {
            fixed.push(node);
        }
    }
    let mut overlaps = FastHashSet::default();
    for node in fixed {
        RouteScan::step(work)?;
        if overlaps.contains(&node) {
            continue;
        }
        for &other in nodes {
            RouteScan::step(work)?;
            let below = router.descends(Some(node), other, work)?;
            let above = router.descends(Some(other), node, work)?;
            if node == other || below || above {
                continue;
            }
            let [a, b] = [body(router, node)?, body(router, other)?];
            if a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y {
                overlaps.insert(node);
                if has_fixed_ancestor(router, other, work)? {
                    overlaps.insert(other);
                }
                break;
            }
        }
    }
    RouteScan::check(work)?;
    Ok(overlaps)
}

fn has_fixed_ancestor(
    router: &WeightedRouter<'_>,
    node: usize,
    work: &mut RouteWork<'_, '_, '_, '_>,
) -> Result<bool, Error> {
    let arena = router.arena;
    let mut current = Some(node);
    while let Some(node) = current {
        RouteScan::step(work)?;
        if arena.ordered_graph.nodes[node].fixed_top_left.is_some() {
            return Ok(true);
        }
        current = arena.owning_container(node);
    }
    Ok(false)
}

fn body(router: &WeightedRouter<'_>, node: usize) -> Result<Box, Error> {
    router.arena.node_box(node)?.ok_or(Error::InvalidGraph)
}
