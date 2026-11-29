// SPDX-License-Identifier: MPL-2.0

//! Source checkpoints for cluster preprocessing.

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
pub(crate) mod stage;

#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{ClusterDiscoveryRequest, cluster_discovery_checkpoint};
