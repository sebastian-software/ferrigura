// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{postprocess,port_interior_balance,edge_simplify}.go and
// internal/quality/{inspection,inspection_geometry,crossings}.go.

use crate::layout_graph::leaf_clusters::Arrangement;
use crate::ovg_seed::flat_search::{Rectangle, enters_box, enters_inset, same_direction};
use crate::{EdgeGeometry, Error, NodeGeometry, Point};

use super::{
    BalanceWork, ClusterBalance, RouteMode, charge_balance, cluster_edges, non_shared_crossing,
    one_pixel_alignment, run_balance,
};

/// The body and ancestry used for positioned route inspection.
#[derive(Clone, Copy)]
pub struct PositionedBalanceNode {
    pub parent: Option<usize>,
    pub container: bool,
    pub rectangular: bool,
    pub visible: bool,
}

/// Properties of one positioned route in source edge order.
#[derive(Clone, Copy)]
pub struct PositionedBalanceEdge {
    pub owners: [usize; 2],
    /// A table-column or diamond endpoint fixes its approach.
    pub fixed_port: bool,
    pub tree: bool,
    pub curve: bool,
    pub visible: bool,
}

/// Balances ordinary routes, then attempts to balance the corridors between
/// fixed endpoint approaches. The text callback inspects the positioned
/// captions for the current route geometry, including route-relative labels.
///
/// # Errors
/// Returns an error for invalid positioned geometry or when the work budget
/// runs out. Both passes publish atomically on success.
pub fn balance_positioned_routes(
    nodes: &[NodeGeometry],
    edges: &mut [EdgeGeometry],
    node_policy: &[PositionedBalanceNode],
    edge_policy: &[PositionedBalanceEdge],
    work: &mut usize,
    text_occlusions: impl Fn(&[EdgeGeometry], &mut usize) -> Result<usize, Error>,
) -> Result<(), Error> {
    balance_positioned_routes_with_clusters(
        nodes,
        edges,
        node_policy,
        edge_policy,
        (&[], &[]),
        work,
        text_occlusions,
    )
}

pub(crate) fn balance_positioned_routes_with_clusters(
    nodes: &[NodeGeometry],
    edges: &mut [EdgeGeometry],
    node_policy: &[PositionedBalanceNode],
    edge_policy: &[PositionedBalanceEdge],
    (membership, arrangements): (&[Option<usize>], &[Option<Arrangement>]),
    work: &mut usize,
    text_occlusions: impl Fn(&[EdgeGeometry], &mut usize) -> Result<usize, Error>,
) -> Result<(), Error> {
    validate(nodes, edges, node_policy, edge_policy, work)?;
    let edge_clusters = cluster_edges(
        nodes.len(),
        edge_policy.iter().map(|edge| edge.owners),
        membership,
        arrangements,
    )?;
    let clusters = ClusterBalance {
        edge_clusters: &edge_clusters,
        arrangements,
    };
    let first_pass: Vec<_> = edges
        .iter()
        .zip(edge_policy)
        .map(|(edge, policy)| {
            if policy.tree
                || policy.fixed_port
                || is_loop(policy)
                || one_pixel_alignment(&edge.points)
            {
                RouteMode::Locked
            } else {
                RouteMode::Ordinary
            }
        })
        .collect();
    let mut staged = edges.to_vec();
    let mut balance_work = BalanceWork {
        rail: work,
        independent_reversal: None,
    };
    run_balance(nodes, &mut staged, &first_pass, clusters, &mut balance_work)?;
    let mut selected = Vec::new();
    let mut fixed_pass = Vec::with_capacity(edges.len());
    for (index, (edge, policy)) in staged.iter().zip(edge_policy).enumerate() {
        charge_balance(work, 1)?;
        if policy.fixed_port
            && !policy.curve
            && !policy.tree
            && !is_loop(policy)
            && edge.points.len() >= 6
        {
            fixed_pass.push(RouteMode::FixedApproaches);
            selected.push(index);
        } else {
            fixed_pass.push(RouteMode::Locked);
        }
    }
    if !selected.is_empty() {
        let policy = GeometryPolicy {
            nodes,
            node_policy,
            edge_policy,
        };
        let before = inspect(&policy, &staged, work, &text_occlusions)?;
        let mut candidate = staged.clone();
        run_balance(
            nodes,
            &mut candidate,
            &fixed_pass,
            clusters,
            &mut BalanceWork {
                rail: work,
                independent_reversal: None,
            },
        )?;
        let mut clear = true;
        for index in selected {
            if !changed_route_is_clear(
                &policy,
                index,
                &staged[index].points,
                &candidate[index].points,
                work,
            )? {
                clear = false;
                break;
            }
        }
        if clear {
            let after = inspect(&policy, &candidate, work, &text_occlusions)?;
            if after.acceptable(before) {
                staged = candidate;
            }
        }
    }
    edges.clone_from_slice(&staged);
    Ok(())
}

fn is_loop(policy: &PositionedBalanceEdge) -> bool {
    policy.owners[0] == policy.owners[1]
}

fn validate(
    nodes: &[NodeGeometry],
    edges: &[EdgeGeometry],
    node_policy: &[PositionedBalanceNode],
    edge_policy: &[PositionedBalanceEdge],
    work: &mut usize,
) -> Result<(), Error> {
    if nodes.len() > crate::MAX_NODES || edges.len() > crate::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if nodes.len() != node_policy.len() || edges.len() != edge_policy.len() {
        return Err(Error::InvalidGraph);
    }
    for (index, (node, policy)) in nodes.iter().zip(node_policy).enumerate() {
        charge_balance(work, 1)?;
        if ![
            node.x,
            node.y,
            node.width,
            node.height,
            node.x + node.width,
            node.y + node.height,
        ]
        .into_iter()
        .all(f64::is_finite)
            || node.width < 0.0
            || node.height < 0.0
            || policy
                .parent
                .is_some_and(|parent| parent >= nodes.len() || parent == index)
        {
            return Err(Error::InvalidGraph);
        }
    }
    for (edge, policy) in edges.iter().zip(edge_policy) {
        charge_balance(work, 1 + edge.points.len())?;
        if policy.owners.into_iter().any(|owner| owner >= nodes.len())
            || edge.points.len() < 2
            || edge
                .points
                .iter()
                .any(|point| !point.x.is_finite() || !point.y.is_finite())
        {
            return Err(Error::InvalidGraph);
        }
    }
    Ok(())
}

struct GeometryPolicy<'a> {
    nodes: &'a [NodeGeometry],
    node_policy: &'a [PositionedBalanceNode],
    edge_policy: &'a [PositionedBalanceEdge],
}

impl GeometryPolicy<'_> {
    fn endpoint_ancestor(
        &self,
        node: usize,
        owners: [usize; 2],
        work: &mut usize,
    ) -> Result<bool, Error> {
        if owners.contains(&node) {
            return Ok(false);
        }
        for owner in owners {
            let mut current = self.node_policy[owner].parent;
            let mut depth = 0;
            while let Some(index) = current {
                charge_balance(work, 1)?;
                if index == node {
                    return Ok(true);
                }
                depth += 1;
                if depth > self.nodes.len() {
                    return Err(Error::InvalidGraph);
                }
                current = self.node_policy[index].parent;
            }
        }
        Ok(false)
    }
}

fn changed_route_is_clear(
    policy: &GeometryPolicy<'_>,
    index: usize,
    before: &[Point],
    after: &[Point],
    work: &mut usize,
) -> Result<bool, Error> {
    let [old_end, end] = [before.len() - 1, after.len() - 1];
    if before[0] != after[0]
        || before[old_end] != after[end]
        || !same_direction(before[0], before[1], after[0], after[1])
        || !same_direction(
            before[old_end - 1],
            before[old_end],
            after[end - 1],
            after[end],
        )
    {
        return Ok(false);
    }
    for pair in after.windows(2) {
        let mut unchanged = false;
        for old in before.windows(2) {
            charge_balance(work, 1)?;
            if pair == old {
                unchanged = true;
                break;
            }
        }
        if unchanged {
            continue;
        }
        let (a, b) = (pair[0], pair[1]);
        if a.x != b.x && a.y != b.y {
            return Ok(false);
        }
        for (node, body) in policy.nodes.iter().enumerate() {
            charge_balance(work, 1)?;
            if body.width <= 0.0
                || body.height <= 0.0
                || policy.endpoint_ancestor(node, policy.edge_policy[index].owners, work)?
            {
                continue;
            }
            if enters_inset(Rectangle::from(body), a, b) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[derive(Debug, Default, PartialEq)]
struct Metrics {
    crossings: usize,
    obstructions: usize,
    text_occlusions: usize,
    length: f64,
}

impl Metrics {
    fn acceptable(self, before: Self) -> bool {
        self.crossings <= before.crossings
            && self.obstructions <= before.obstructions
            && self.text_occlusions <= before.text_occlusions
            && self.length <= before.length * 1.1
    }
}

fn inspect(
    policy: &GeometryPolicy<'_>,
    edges: &[EdgeGeometry],
    work: &mut usize,
    text_occlusions: &impl Fn(&[EdgeGeometry], &mut usize) -> Result<usize, Error>,
) -> Result<Metrics, Error> {
    let (mut size, mut count) = (0.0, 0_u32);
    for (node, policy) in policy.nodes.iter().zip(policy.node_policy) {
        charge_balance(work, 1)?;
        if policy.visible && !policy.container {
            size += (node.width + node.height) / 2.0;
            count += 1;
        }
    }
    let scale = (size / f64::from(count.max(1))).max(1.0);
    let mut metrics = Metrics::default();
    let visible: Vec<_> = edges
        .iter()
        .zip(policy.edge_policy)
        .filter(|(_, policy)| policy.visible)
        .collect();
    for (index, &(edge, _)) in visible.iter().enumerate() {
        charge_balance(work, 1)?;
        let mut length = 0.0;
        for pair in edge.points.windows(2) {
            charge_balance(work, 1)?;
            length += (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
        }
        metrics.length += length / scale;
        for &(other, _) in &visible[index + 1..] {
            charge_balance(work, 1)?;
            for pair in edge.points.windows(2) {
                charge_balance(work, 1)?;
                for other_pair in other.points.windows(2) {
                    charge_balance(work, 1)?;
                    metrics.crossings += usize::from(non_shared_crossing(pair, other_pair));
                }
            }
        }
    }
    if !metrics.length.is_finite() {
        return Err(Error::InvalidGraph);
    }
    for (node, (body, node_policy)) in policy.nodes.iter().zip(policy.node_policy).enumerate() {
        charge_balance(work, 1)?;
        if !node_policy.visible || !node_policy.rectangular {
            continue;
        }
        for &(edge, edge_policy) in &visible {
            charge_balance(work, 1)?;
            if edge_policy.curve || policy.endpoint_ancestor(node, edge_policy.owners, work)? {
                continue;
            }
            for (segment, pair) in edge.points.windows(2).enumerate() {
                charge_balance(work, 1)?;
                if segment == 0 && node == edge_policy.owners[0]
                    || segment == edge.points.len() - 2 && node == edge_policy.owners[1]
                {
                    continue;
                }
                if enters_box(Rectangle::from(body), pair[0], pair[1]) {
                    metrics.obstructions += 1;
                    break;
                }
            }
        }
    }
    metrics.text_occlusions = text_occlusions(edges, work)?;
    Ok(metrics)
}

#[cfg(test)]
mod tests;
