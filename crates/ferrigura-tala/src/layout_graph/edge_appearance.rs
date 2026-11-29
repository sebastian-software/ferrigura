// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/edge.go and internal/routing/ovg_edge_router.go.

/// Authored edge paint used by route overlap and ordering.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    pub opacity: Option<String>,
    pub stroke: Option<String>,
    pub stroke_width: Option<String>,
    pub stroke_dash: Option<String>,
    pub animated: Option<String>,
}
