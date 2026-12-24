// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{tunnel,ovg,ovg_resource}.go.

use super::super::tunnels::{TUNNEL_SPACING, TunnelRanges, TunnelWork};
use super::{
    OvgResource, SourceOvgBuild, SourceRouteGuard, intersections::node_bounds, ports::SourceOvg,
};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::geometry::go_min;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::node_shape::D2ShapeKind;
use crate::{Error, Point};

struct TunnelWorkAdapter<'a, 'b, 'c> {
    work: &'a mut SourceOvgBuild<'b>,
    stage: &'a mut SourceRouteGuard<'c>,
}

impl TunnelWork for TunnelWorkAdapter<'_, '_, '_> {
    fn step(&mut self) -> Result<(), Error> {
        self.work.step(self.stage)
    }

    fn checkpoint(&self) -> Result<(), Error> {
        self.work.check()
    }
}

pub(super) struct Tunnel {
    owners: [usize; 2],
    points: [Point; 2],
}

impl GraphArena {
    pub(super) fn source_ovg_tunnel_ranges(
        &self,
        view: ViewId,
        endpoints: [usize; 2],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Option<TunnelRanges>, Error> {
        work.check()?;
        self.source_tunnel_ranges(
            view,
            endpoints,
            true,
            &mut TunnelWorkAdapter { work, stage },
        )
    }
}

impl SourceOvg {
    pub(super) fn add_tunnels(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let tunnels = build_tunnels(arena, view, work, stage)?;
        for tunnel in tunnels {
            work.step(stage)?;
            let mut ends = [0; 2];
            for (index, (owner, point)) in tunnel.owners.into_iter().zip(tunnel.points).enumerate()
            {
                work.step(stage)?;
                let next_vertex = self.vertices.len();
                let canonical = self.add_point(point, work, stage)?;
                if canonical != next_vertex {
                    work.step(stage)?;
                }
                Self::add_owner(&mut self.vertices[canonical], owner, 0);
                self.states[canonical].tunnel = true;
                self.ports.entry(owner).or_default().push(canonical);
                ends[index] = canonical;
            }
            let [from, to] = ends;
            self.connect_metered(from, to, work, stage)?;
        }
        work.check()
    }
}

pub(super) fn build_tunnels(
    arena: &GraphArena,
    view: ViewId,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<Vec<Tunnel>, Error> {
    work.check()?;
    let mut tunnels = Vec::new();
    let mut special = FastHashSet::default();
    for cluster in arena.clusters(view).values() {
        work.step(stage)?;
        for &node in &arena.cluster_records[cluster.0].nodes {
            work.step(stage)?;
            special.insert(node);
        }
    }
    if let Some(trees) = arena.node_to_tree(view) {
        for &node in trees.keys() {
            work.step(stage)?;
            special.insert(node);
        }
    }
    let mut searched = FastHashSet::default();
    for &node in &arena.view(view).nodes {
        work.step(stage)?;
        if special.contains(&node) || arena.source_shape_kind(node) == D2ShapeKind::Table {
            continue;
        }
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            work.step(stage)?;
            let other = adjacent(arena, node, edge);
            if other == node || special.contains(&other) || !searched.insert([node, other]) {
                continue;
            }
            searched.insert([other, node]);
            build_tunnels_between(arena, view, [node, other], &mut tunnels, work, stage)?;
        }
    }
    Ok(tunnels)
}

fn build_tunnels_between(
    arena: &GraphArena,
    view: ViewId,
    [first, second]: [usize; 2],
    tunnels: &mut Vec<Tunnel>,
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<(), Error> {
    work.check()?;
    let first_below_second =
        arena.is_source_route_descendant_with(first, second, || work.step(stage))?;
    let second_below_first =
        arena.is_source_route_descendant_with(second, first, || work.step(stage))?;
    if first_below_second || second_below_first {
        return Ok(());
    }
    let Some(ranges) = arena.source_ovg_tunnel_ranges(view, [first, second], work, stage)? else {
        return Ok(());
    };
    let mut remaining_edges: f64 = 0.0;
    for &edge in &arena.ordered_graph.nodes[first].incident_edges {
        work.step(stage)?;
        if adjacent(arena, first, edge) == second {
            remaining_edges += 1.0;
        }
    }
    for range in ranges.spans {
        work.step(stage)?;
        let length = range.end - range.start;
        let fit = go_min((length / TUNNEL_SPACING).floor(), remaining_edges);
        let mut index = 1.0;
        while index <= fit {
            work.step(stage)?;
            let across = (range.start + index * length / (fit + 1.0)).round();
            for _ in 0..2 {
                work.step(stage)?;
                work.reserve(OvgResource::Nodes, 1)?;
            }
            work.step(stage)?;
            let axis = usize::from(!ranges.horizontal);
            let [a, b] = [
                node_bounds(arena, first)?[axis],
                node_bounds(arena, second)?[axis],
            ];
            let [first_along, second_along] = if a[0] > b[0] {
                [a[0], b[1]]
            } else {
                [a[1], b[0]]
            };
            let points = [first_along, second_along].map(|along| {
                if ranges.horizontal {
                    Point {
                        x: along,
                        y: across,
                    }
                } else {
                    Point {
                        x: across,
                        y: along,
                    }
                }
            });
            tunnels.push(Tunnel {
                owners: [first, second],
                points,
            });
            remaining_edges -= 1.0;
            index += 1.0;
        }
    }
    Ok(())
}

fn adjacent(arena: &GraphArena, node: usize, edge: usize) -> usize {
    let edge = &arena.ordered_graph.edges[edge];
    if edge.from == node {
        edge.to
    } else {
        edge.from
    }
}
