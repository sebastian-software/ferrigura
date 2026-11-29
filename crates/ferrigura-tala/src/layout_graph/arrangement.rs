// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/cluster.go.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, Serialize)]
pub enum Arrangement {
    Row,
    Column,
}

impl Arrangement {
    pub(crate) const fn vessel_flow_preference(self) -> (i32, f64) {
        let compass = match self {
            Self::Row => 4,
            Self::Column => 2,
        };
        (compass, 0.2)
    }
}

/// Ordered graph cluster geometry projected to positioned node slots.
#[derive(Clone, serde::Deserialize)]
pub struct RoutingCluster {
    /// Members in the cluster's visual order.
    pub members: Vec<usize>,
    pub arrangement: Arrangement,
    pub desired: Arrangement,
}
