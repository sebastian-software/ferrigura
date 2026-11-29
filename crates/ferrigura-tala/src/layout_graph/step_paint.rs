// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/sequence.go.

use serde::{Deserialize, Serialize};

/// One step's export order, layering and fill opacity.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepPaint {
    pub order: i64,
    #[serde(default)]
    pub z_index: i64,
    pub opaque: bool,
}
