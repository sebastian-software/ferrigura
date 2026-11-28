// SPDX-License-Identifier: MPL-2.0

//! Source checkpoints for cluster preprocessing.

mod proof;
pub(crate) mod stage;

pub use proof::{ClusterDiscoveryRequest, cluster_discovery_checkpoint};
