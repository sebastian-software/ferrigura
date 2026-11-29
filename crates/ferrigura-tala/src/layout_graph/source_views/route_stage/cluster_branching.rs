// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{postprocess,cluster_route_guard}.go.

use std::collections::HashMap;

use super::super::ClusterId;
use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::Point;
use crate::layout_graph::{geometry::segment_intersects_box, leaf_clusters::Arrangement};
use crate::limits::Cancellation;

pub(super) const STAGE: &str = "FixClusterEdgeBranching";

impl GraphArena {
    pub(crate) fn fix_source_cluster_edge_branching(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.run_source_route_stage(view, &[], STAGE, cancellation, |arena, work| {
            arena.fix_live_cluster_branches(view, work)
        })
    }

    pub(super) fn fix_live_cluster_branches(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for index in 0..self.view(view).nodes.len() {
            work.step()?;
            let node = self.view(view).nodes[index];
            let incident = &self.ordered_graph.nodes[node].incident_edges;
            if incident.len() <= 1 || self.node_state[node].cluster.is_some() {
                continue;
            }
            let mut groups = Vec::<BranchGroup>::new();
            let mut by_cluster = HashMap::<ClusterId, usize>::new();
            for &edge in incident {
                work.step()?;
                if self.port_path(edge).len() != 4 {
                    continue;
                }
                let record = &self.ordered_graph.edges[edge];
                let from_external = record.from == node;
                let other = if from_external {
                    record.to
                } else {
                    record.from
                };
                let Some(cluster) = self.node_state[other].cluster else {
                    continue;
                };
                let membership = &self.cluster_records[cluster.0];
                if membership.arrangement != membership.desired_arrangement {
                    continue;
                }
                let index = *by_cluster.entry(cluster).or_insert_with(|| {
                    let index = groups.len();
                    groups.push(BranchGroup {
                        along_x: membership.arrangement == Some(Arrangement::Row),
                        from_external,
                        edges: Vec::new(),
                    });
                    index
                });
                let group = &mut groups[index];
                group.from_external = from_external;
                group.edges.push(edge);
            }
            // Go ranges over a cluster map here. Keep encounter order for the
            // otherwise unordered groups, and preserve incidence within each.
            for group in groups {
                work.step()?;
                group.rejoin(self, view, work)?;
            }
        }
        work.finish()
    }
}

struct BranchGroup {
    along_x: bool,
    from_external: bool,
    edges: Vec<usize>,
}

impl BranchGroup {
    fn rejoin(
        &self,
        arena: &mut GraphArena,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let external = if self.from_external { 0 } else { 3 };
        let near = if self.from_external { 1 } else { 2 };
        let coordinate = |point: Point| if self.along_x { point.x } else { point.y };
        let mut back = false;
        let mut front = false;
        for &edge in &self.edges {
            work.step()?;
            let points = arena.port_path(edge);
            let own = coordinate(points[external]);
            let member = coordinate(points[3 - external]);
            back |= member < own;
            front |= member > own;
        }
        if !back || !front {
            return Ok(());
        }

        let mut originals = Vec::with_capacity(self.edges.len());
        for &edge in &self.edges {
            work.step()?;
            let points = arena.port_path(edge);
            originals.push([points[1], points[2]]);
        }
        let mut winner = None;
        let mut best_cost = 0.0;
        'trials: for bends in &originals {
            work.step()?;
            self.restore(arena, &originals, work)?;
            let candidate = bends[near - 1];
            let mut total = 0.0;
            for &edge in &self.edges {
                work.step()?;
                let old = route_cost(arena, view, edge, work)?;
                // Go restores the two bends with fresh points before each
                // trial, so neither restored bend can be the saved pointer.
                self.move_bend(arena, edge, near, candidate);
                if route_passes_node(arena, view, edge, work)? {
                    continue 'trials;
                }
                let new = route_cost(arena, view, edge, work)?;
                total += new;
                if new > old {
                    continue 'trials;
                }
            }
            if winner.is_none() || total < best_cost {
                winner = Some(candidate);
                best_cost = total;
            }
        }
        self.restore(arena, &originals, work)?;
        if let Some(candidate) = winner {
            for &edge in &self.edges {
                work.step()?;
                self.move_bend(arena, edge, near, candidate);
            }
        }
        Ok(())
    }

    fn restore(
        &self,
        arena: &mut GraphArena,
        originals: &[[Point; 2]],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for (&edge, original) in self.edges.iter().zip(originals) {
            work.step()?;
            arena.edge_routes.get_mut(&edge).expect("four point branch")[1..3]
                .copy_from_slice(original);
            // Go replaces both bend objects here even when their values agree.
            #[cfg(test)]
            work.notify_route_write(edge);
        }
        Ok(())
    }

    fn move_bend(&self, arena: &mut GraphArena, edge: usize, near: usize, bend: Point) {
        let route = arena.edge_routes.get_mut(&edge).expect("four point branch");
        route[near] = bend;
        let far = &mut route[3 - near];
        if self.along_x {
            far.y = bend.y;
        } else {
            far.x = bend.x;
        }
    }
}

fn route_cost(
    arena: &GraphArena,
    view: ViewId,
    edge: usize,
    work: &mut SourceRouteGuard<'_>,
) -> Result<f64, Error> {
    arena.source_estimate_route_cost(
        arena.port_path(edge),
        Some(edge),
        &arena.view(view).edges,
        work,
    )
}

fn route_passes_node(
    arena: &GraphArena,
    view: ViewId,
    edge: usize,
    work: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let record = &arena.ordered_graph.edges[edge];
    for &node in &arena.view(view).nodes {
        work.step()?;
        if arena.is_descendant_of(record.from, node) || arena.is_descendant_of(record.to, node) {
            continue;
        }
        let bounds = arena
            .node_box(node)?
            .map(|body| [[body.x, body.right()], [body.y, body.bottom()]]);
        for pair in arena.port_path(edge).windows(2) {
            work.step()?;
            if segment_intersects_box(Some(pair[0]), Some(pair[1]), bounds) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use crate::layout_graph::source_views::route_stage::proof::SourceRouteStageScenario;
    use crate::{Point, limits::Cancellation};
    use serde_json::json;

    #[test]
    fn source_cluster_branching_chooses_lowest_cost_point() {
        let node = |id, x| json!({"id":id,"position":{"x":x,"y":x},"size":[10.0,10.0]});
        let points = |rows: [[f64; 2]; 4]| rows.map(|[x, y]| json!({"x":x,"y":y}));
        let input: SourceRouteStageScenario = serde_json::from_value(json!({
            "graph": {
                "nodes": [node(1,10000),node(2,11000),node(3,12000),node(4,11000)],
                "edges": [
                    {"endpoints":[0,1],"points":points([[0.0,0.0],[0.0,-10.0],[-100.0,-10.0],[-100.0,100.0]])},
                    {"endpoints":[0,2],"points":points([[0.0,0.0],[0.0,10.0],[100.0,10.0],[100.0,-5.0]])}
                ],
                "master":{"nodes":[0,1,2],"edges":[0,1]},"components":[],"obstacles":[]
            },
            "clusters":[{"vessel":3,"members":[1,2],"edges":[0,1],"arrangement":"Row","desiredArrangement":"Row"}],
            "routeCapacities":[9,15],"limit":50000000,"cancelAt":0,"panicAt":0
        })).unwrap();
        let (mut arena, view) = input.arena().unwrap();
        let backing = [0, 1].map(|edge| arena.port_path(edge).as_ptr());
        arena
            .fix_source_cluster_edge_branching(view, Cancellation::None)
            .unwrap();
        assert_eq!(
            arena.port_path(0)[1..3],
            [Point { x: 0.0, y: 10.0 }, Point { x: -100.0, y: 10.0 }]
        );
        assert_eq!(
            arena.port_path(1)[1..3],
            [Point { x: 0.0, y: 10.0 }, Point { x: 100.0, y: 10.0 }]
        );
        assert_eq!([0, 1].map(|edge| arena.port_path(edge).as_ptr()), backing);
    }
}
