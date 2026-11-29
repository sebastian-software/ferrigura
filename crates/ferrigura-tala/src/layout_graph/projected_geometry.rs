// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, patch.go and result_validate.go.

use serde::{Deserialize, Serialize};

use crate::route_output::Anchor;
use crate::{EdgeGeometry, NodeGeometry};

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceNodeGeometry {
    #[serde(flatten)]
    pub geometry: NodeGeometry,
    pub caption: Option<SourceNodeCaption>,
    pub icon_position: Option<i8>,
    pub font_size: Option<i32>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceNodeCaption {
    /// Ordinal from D2's label.Position.
    pub position: i8,
    pub size: [u32; 2],
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceEdgeGeometry {
    #[serde(flatten)]
    pub geometry: EdgeGeometry,
    pub caption: Option<SourceEdgeCaption>,
    pub is_curve: bool,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct SourceEdgeCaption {
    pub anchor: Anchor,
    pub percentage: f64,
    pub size: [u32; 2],
}
