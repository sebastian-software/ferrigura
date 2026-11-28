// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{cluster_route_guard,cost,postprocess,tuning}.go.

use super::super::grid::charge;
use super::{Rectangle, euclidean};
use crate::balance::non_shared_crossing;
use crate::layout_graph::leaf_clusters::Arrangement;
use crate::{Error, NodeGeometry, Point};

const TURN_PENALTY: f64 = 1.4;
const CROSSING_WEIGHT: f64 = 0.110_592;

pub(crate) struct BranchTopology<'a> {
    pub edge_owners: &'a [[usize; 2]],
    /// Incident edges in the active graph's per-node order.
    pub incident: &'a [Vec<usize>],
    pub member_clusters: &'a [Option<usize>],
    /// Only clusters already in their desired arrangement are eligible.
    pub arrangements: &'a [Option<Arrangement>],
}

/// Rejoins four-point branches from opposite sides onto an existing bend,
/// provided every route can take that bend without adding cost or obstacles.
pub(crate) fn fix_cluster_edge_branching(
    nodes: &[NodeGeometry],
    topology: BranchTopology<'_>,
    paths: &mut [Vec<Point>],
    work: &mut usize,
) -> Result<(), Error> {
    let BranchTopology {
        edge_owners,
        incident,
        member_clusters,
        arrangements,
    } = topology;
    if nodes.len() > crate::MAX_NODES || paths.len() > crate::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if nodes.len() != incident.len()
        || nodes.len() != member_clusters.len()
        || paths.len() != edge_owners.len()
        || edge_owners
            .iter()
            .flatten()
            .any(|&node| node >= nodes.len())
        || member_clusters
            .iter()
            .flatten()
            .any(|&cluster| cluster >= arrangements.len())
    {
        return Err(Error::InvalidGraph);
    }
    for path in paths.iter() {
        charge(work, path.len())?;
        if path.len() < 2
            || path
                .iter()
                .any(|point| !point.x.is_finite() || !point.y.is_finite())
        {
            return Err(Error::InvalidGraph);
        }
    }
    let mut staged = paths.to_vec();
    let bodies = nodes.iter().map(Rectangle::from).collect::<Vec<_>>();
    for (node, (cluster, edges)) in member_clusters.iter().zip(incident).enumerate() {
        charge(work, 1)?;
        if cluster.is_some() || edges.len() <= 1 {
            continue;
        }
        let mut groups = Vec::new();
        for &edge in edges {
            charge(work, 1)?;
            let owners = *edge_owners.get(edge).ok_or(Error::InvalidGraph)?;
            let from_external = owners[0] == node;
            let other = if from_external {
                owners[1]
            } else if owners[1] == node {
                owners[0]
            } else {
                return Err(Error::InvalidGraph);
            };
            let Some(cluster) = member_clusters[other] else {
                continue;
            };
            let Some(arrangement) = arrangements[cluster] else {
                continue;
            };
            if staged[edge].len() == 4 {
                add_branch(&mut groups, edge, cluster, arrangement, from_external);
            }
        }
        for group in groups {
            group.fix(&bodies, edge_owners, &mut staged, work)?;
        }
    }
    paths.clone_from_slice(&staged);
    Ok(())
}

struct BranchGroup {
    cluster: usize,
    arrangement: Arrangement,
    from_external: bool,
    edges: Vec<usize>,
}

fn add_branch(
    groups: &mut Vec<BranchGroup>,
    edge: usize,
    cluster: usize,
    arrangement: Arrangement,
    from_external: bool,
) {
    if let Some(group) = groups.iter_mut().find(|group| group.cluster == cluster) {
        group.from_external = from_external;
        group.edges.push(edge);
    } else {
        groups.push(BranchGroup {
            cluster,
            arrangement,
            from_external,
            edges: vec![edge],
        });
    }
}

impl BranchGroup {
    fn fix(
        &self,
        bodies: &[Rectangle],
        owners: &[[usize; 2]],
        paths: &mut [Vec<Point>],
        work: &mut usize,
    ) -> Result<(), Error> {
        charge(work, 1)?;
        if !self.spans_external_port(paths, work)? {
            return Ok(());
        }
        let bends: Vec<_> = self
            .edges
            .iter()
            .map(|&edge| [paths[edge][1], paths[edge][2]])
            .collect();
        charge(work, bends.len())?;
        let first_bend = usize::from(!self.from_external);
        let mut best = None;
        for inner in &bends {
            charge(work, 1)?;
            self.restore_bends(&bends, paths, work)?;
            let point = inner[first_bend];
            let mut total = 0.0;
            let mut accepted = true;
            for &edge in &self.edges {
                charge(work, 1)?;
                let previous_cost = estimate_route_cost(paths, edge, work)?;
                self.move_bend(&mut paths[edge], point, first_bend);
                if hits_obstacle(&paths[edge], owners[edge], bodies, work)? {
                    accepted = false;
                    break;
                }
                let cost = estimate_route_cost(paths, edge, work)?;
                if cost > previous_cost {
                    accepted = false;
                    break;
                }
                total += cost;
            }
            if accepted && best.is_none_or(|(best_cost, _)| total < best_cost) {
                best = Some((total, point));
            }
        }
        self.restore_bends(&bends, paths, work)?;
        if let Some((_, point)) = best {
            for &edge in &self.edges {
                charge(work, 1)?;
                self.move_bend(&mut paths[edge], point, first_bend);
            }
        }
        Ok(())
    }

    fn spans_external_port(&self, paths: &[Vec<Point>], work: &mut usize) -> Result<bool, Error> {
        let mut back = false;
        let mut front = false;
        for &edge in &self.edges {
            charge(work, 1)?;
            let path = &paths[edge];
            let coord = |point: Point| match self.arrangement {
                Arrangement::Row => point.x,
                Arrangement::Column => point.y,
            };
            let [external, member] = if self.from_external {
                [path[0], path[3]]
            } else {
                [path[3], path[0]]
            };
            back |= coord(member) < coord(external);
            front |= coord(member) > coord(external);
        }
        Ok(back && front)
    }

    fn restore_bends(
        &self,
        bends: &[[Point; 2]],
        paths: &mut [Vec<Point>],
        work: &mut usize,
    ) -> Result<(), Error> {
        for (&edge, original) in self.edges.iter().zip(bends) {
            charge(work, 1)?;
            paths[edge][1..3].copy_from_slice(original);
        }
        Ok(())
    }

    fn move_bend(&self, path: &mut [Point], point: Point, near: usize) {
        path[1 + near] = point;
        match self.arrangement {
            Arrangement::Row => path[2 - near].y = point.y,
            Arrangement::Column => path[2 - near].x = point.x,
        }
    }
}

fn estimate_route_cost(paths: &[Vec<Point>], edge: usize, work: &mut usize) -> Result<f64, Error> {
    let path = &paths[edge];
    let mut length = 0.0;
    for segment in path.windows(2) {
        charge(work, 1)?;
        length += euclidean(segment[0], segment[1]);
    }
    let mut crossings = 0_u32;
    for (other, route) in paths.iter().enumerate() {
        charge(work, 1)?;
        if other == edge {
            continue;
        }
        for first in path.windows(2) {
            for second in route.windows(2) {
                charge(work, 1)?;
                crossings += u32::from(non_shared_crossing(first, second));
            }
        }
    }
    let turns = i32::try_from(path.len()).map_err(|_| Error::WorkLimit)? - 2;
    Ok(length * TURN_PENALTY.powi(turns) + CROSSING_WEIGHT * f64::from(crossings))
}

fn hits_obstacle(
    path: &[Point],
    owners: [usize; 2],
    bodies: &[Rectangle],
    work: &mut usize,
) -> Result<bool, Error> {
    for (node, body) in bodies.iter().enumerate() {
        charge(work, 1)?;
        if owners.contains(&node) {
            continue;
        }
        for edge in path.windows(2) {
            charge(work, 1)?;
            if body.intersects(edge[0], edge[1]) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
