// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/codec.go.

use std::fmt;

use super::{GraphArena, ViewId, preflight::PreflightError};
use crate::limits::{Cancellation, WorkError};

mod decode;
mod encode;
mod format;
mod preflight;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
mod wire;

#[derive(Debug)]
pub(crate) enum GraphJsonError {
    Invalid(String),
    Preflight(PreflightError),
    Work(WorkError),
    Json(serde_json::Error),
}

impl GraphJsonError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl From<WorkError> for GraphJsonError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl fmt::Display for GraphJsonError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(error) => out.write_str(error),
            Self::Preflight(PreflightError::MissingRecord(kind)) => {
                write!(out, "TALA engine topology contains nil {kind}")
            }
            Self::Preflight(PreflightError::Cycle(kind)) => write!(out, "TALA engine {kind} cycle"),
            Self::Preflight(PreflightError::Depth("tree child" | "tree parent")) => {
                write!(
                    out,
                    "TALA engine tree depth exceeds limit {}",
                    crate::limits::MAX_TOPOLOGY_DEPTH
                )
            }
            Self::Preflight(PreflightError::TreeNode(id)) => {
                write!(out, "TALA engine node {id} is owned by multiple trees")
            }
            Self::Preflight(
                PreflightError::TreeOwnership(message) | PreflightError::TreeIndex(message),
            ) => {
                write!(out, "TALA engine {message}")
            }
            Self::Preflight(error) => write!(out, "{error:?}"),
            Self::Work(error) => error.fmt(out),
            Self::Json(error) => {
                let message = error.to_string();
                if let Some(field) = message
                    .strip_prefix("unknown field `")
                    .and_then(|rest| rest.split('`').next())
                {
                    write!(out, "json: unknown field {field:?}")
                } else {
                    out.write_str(&message)
                }
            }
        }
    }
}

impl std::error::Error for GraphJsonError {}

impl GraphArena {
    /// Encodes a source view using pinned Go's graph ownership and wire references.
    pub(crate) fn marshal_source_graph(
        source: Option<(&Self, ViewId)>,
        cancellation: Option<Cancellation<'_>>,
    ) -> Result<Vec<u8>, GraphJsonError> {
        let graph = encode::serialize(source, cancellation)?;
        format::marshal(&graph)
    }
}

impl GraphArena {
    /// Decodes the pinned Go graph wire format, publishing only on success.
    pub(crate) fn unmarshal_source_graph(
        data: &[u8],
        destination: Option<&mut Self>,
        cancellation: Option<Cancellation<'_>>,
    ) -> Result<(), GraphJsonError> {
        use serde::{Deserialize, de::IgnoredAny};
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut parser = serde_json::Deserializer::from_slice(data);
            let graph =
                Option::<wire::Graph>::deserialize(&mut parser).map_err(GraphJsonError::Json)?;
            if parser.end().is_err() {
                IgnoredAny::deserialize(&mut parser).map_err(GraphJsonError::Json)?;
                return Err(GraphJsonError::invalid("graph JSON contains trailing data"));
            }
            decode::deserialize(graph.as_ref(), destination, cancellation)
        }))
        .unwrap_or_else(|_| {
            Err(GraphJsonError::invalid(
                "deserialize graph failed due to an internal invariant",
            ))
        })
    }
}

#[cfg(test)]
mod tests;
