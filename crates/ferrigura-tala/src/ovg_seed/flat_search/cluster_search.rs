// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_edge_router,slingshot}.go.

use super::super::slingshot::Orientation;
use crate::layout_graph::leaf_clusters::Arrangement;
use crate::{Error, NodeGeometry};

pub use crate::layout_graph::leaf_clusters::Arrangement as ClusterArrangement;

#[derive(Clone, serde::Deserialize)]
pub struct RoutingCluster {
    /// Members in the cluster's visual order.
    pub members: Vec<usize>,
    pub arrangement: Arrangement,
    pub desired: Arrangement,
}

#[derive(Default)]
pub(super) struct ClusterLookup {
    groups: Vec<RoutingCluster>,
    membership: Vec<Option<usize>>,
}

#[derive(Default)]
pub(super) struct ClusterPolicy<'a> {
    pub members: [Option<&'a [usize]>; 2],
    /// Opposite-facing canonical port flags for source and target.
    pub facing_ports: Option<[u8; 2]>,
    pub even_arranged_source: bool,
}

impl ClusterLookup {
    pub(super) fn groups(&self) -> &[RoutingCluster] {
        &self.groups
    }

    pub(super) fn is_member(&self, node: usize) -> bool {
        self.membership.get(node).is_some_and(Option::is_some)
    }

    pub(super) fn owners(&self) -> impl Iterator<Item = usize> + '_ {
        self.membership
            .iter()
            .enumerate()
            .filter_map(|(node, cluster)| cluster.map(|_| node))
    }

    pub(super) fn new(nodes: usize, clusters: Vec<RoutingCluster>) -> Result<Self, Error> {
        let mut membership = vec![None; nodes];
        for (cluster, group) in clusters.iter().enumerate() {
            if group.members.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            for &member in &group.members {
                let slot = membership.get_mut(member).ok_or(Error::InvalidGraph)?;
                if slot.replace(cluster).is_some() {
                    return Err(Error::InvalidGraph);
                }
            }
        }
        Ok(Self {
            groups: clusters,
            membership,
        })
    }

    pub(super) fn has_other_member(&self, owner: usize, endpoints: [usize; 2]) -> bool {
        let Some(group) = self.membership.get(owner).copied().flatten() else {
            return false;
        };
        endpoints.into_iter().any(|peer| {
            peer != owner && self.membership.get(peer).copied().flatten() == Some(group)
        })
    }

    pub(super) fn policy<'a>(
        &'a self,
        owners: [usize; 2],
        nodes: &[NodeGeometry],
    ) -> ClusterPolicy<'a> {
        let clusters = owners.map(|node| {
            self.membership
                .get(node)
                .copied()
                .flatten()
                .map(|group| &self.groups[group])
        });
        if clusters.iter().all(Option::is_none) {
            return ClusterPolicy::default();
        }
        let desirable = clusters
            .iter()
            .zip([owners[1], owners[0]])
            .all(|(cluster, other)| {
                cluster.is_none_or(|cluster| desirable_arrangement(cluster, &nodes[other], nodes))
            });
        let even_arranged_source = clusters[0].is_some_and(|cluster| {
            cluster.members.len().is_multiple_of(2) && cluster.arrangement == cluster.desired
        });
        let facing_ports = desirable.then(|| {
            let [source, target] = owners.map(|index| &nodes[index]);
            [
                facing_mask(Orientation::between(source, target)),
                facing_mask(Orientation::between(target, source)),
            ]
        });
        ClusterPolicy {
            members: clusters.map(|group| group.map(|cluster| cluster.members.as_slice())),
            facing_ports,
            even_arranged_source,
        }
    }
}

fn desirable_arrangement(
    cluster: &RoutingCluster,
    target: &NodeGeometry,
    nodes: &[NodeGeometry],
) -> bool {
    let first = &nodes[cluster.members[0]];
    let last = &nodes[*cluster
        .members
        .last()
        .expect("clusters contain at least two nodes")];
    let bounds = NodeGeometry {
        id: String::new(),
        x: first.x,
        y: first.y,
        width: last.x + last.width - first.x,
        height: last.y + last.height - first.y,
    };
    matches!(
        (cluster.arrangement, Orientation::between(&bounds, target)),
        (Arrangement::Row, Orientation::Top | Orientation::Bottom)
            | (Arrangement::Column, Orientation::Left | Orientation::Right)
    )
}

fn facing_mask(direction: Orientation) -> u8 {
    let [top, left, bottom, right] = [1, 2, 4, 8];
    match direction {
        Orientation::TopLeft => bottom | right,
        Orientation::Top => bottom,
        Orientation::TopRight => bottom | left,
        Orientation::Left => right,
        Orientation::Overlap => 0,
        Orientation::Right => left,
        Orientation::BottomLeft => top | right,
        Orientation::Bottom => top,
        Orientation::BottomRight => top | left,
    }
}
