// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/{sequences,step_paths}.go and
// internal/layoutgraph/sequence.go.

//! The pinned engine's sequence preprocessing kernels.

mod discovery;
mod geometry;

pub use discovery::{StepGraph, StepNode, StepTransition, identify_sequences};
pub use geometry::build_sequence_geometry;

mod presentation;
#[cfg(any(test, feature = "oracle-probes"))]
mod probe;
mod stage;
pub use presentation::{StepPresentation, compatible_step_geometry};

#[cfg(any(test, feature = "oracle-probes"))]
pub use probe::{AddSequencesCapture, AddSequencesRequest, add_sequences_checkpoint};
pub(crate) use stage::{add_sequences, sequence_defining_edges};
