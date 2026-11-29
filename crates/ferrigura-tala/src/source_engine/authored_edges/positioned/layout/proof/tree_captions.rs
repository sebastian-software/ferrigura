// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/tree_caption_test.go.

use super::*;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct NodeLabels {
    label_position: Option<i8>,
    icon_position: Option<i8>,
    label_size: [i64; 2],
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct EdgeLabels {
    is_curve: bool,
    label_position: Option<i8>,
    label_percentage: Option<f64>,
    label_size: [i64; 2],
}

fn assert_layouts(test: &str, count: usize) {
    let snapshot = include_str!("../tree-captions.json");
    let cases: Vec<LayoutReceipt> = serde_json::from_str(snapshot).unwrap();
    let mut matched = 0;
    for case in cases
        .into_iter()
        .filter(|case| case.name.split('/').next() == Some(test))
    {
        matched += 1;
        let geometry = geometry(&observe(case.scenario).unwrap());
        if test == "TestIncomingTreeFanRendersWithoutZeroLengthSegments" {
            for route in &geometry.routes {
                assert!(route.windows(2).all(|points| points[0] != points[1]));
            }
        }
        assert_geometry(&geometry, &case.expected, &case.name);
    }
    assert_eq!(matched, count, "{test}");
}

fn geometry(actual: &AuthoredLayoutObservation) -> LayoutGeometry {
    let boxes: Vec<_> = actual
        .objects
        .iter()
        .map(|object| {
            let [x, y] = object.top_left.unwrap();
            let [width, height] = object.size.unwrap();
            [x, y, width, height]
        })
        .collect();
    let routes: Vec<Vec<_>> = actual
        .edges
        .iter()
        .map(|edge| {
            edge.points
                .iter()
                .map(|point| {
                    let point = point.unwrap();
                    [point.x, point.y]
                })
                .collect()
        })
        .collect();
    let node_labels: Vec<_> = actual
        .objects
        .iter()
        .map(|node| NodeLabels {
            label_position: node.label_position,
            icon_position: node.icon_position,
            label_size: node.label_size,
        })
        .collect();
    let edge_labels: Vec<_> = actual
        .edges
        .iter()
        .zip(&actual.edge_label_sizes)
        .map(|(edge, &label_size)| EdgeLabels {
            is_curve: edge.is_curve,
            label_position: edge.label_position,
            label_percentage: edge.label_percentage,
            label_size,
        })
        .collect();
    LayoutGeometry {
        boxes,
        routes,
        node_labels,
        edge_labels,
    }
}

#[derive(Deserialize)]
pub(super) struct LayoutReceipt {
    pub(super) name: String,
    pub(super) scenario: AuthoredLayoutScenario,
    #[serde(flatten)]
    expected: LayoutGeometry,
}

impl LayoutReceipt {
    pub(super) fn assert_layout(self) {
        let _ = self.into_matching_layout();
    }

    pub(super) fn into_matching_layout(self) -> AuthoredLayoutObservation {
        let layout = observe(self.scenario).unwrap();
        assert_geometry(&geometry(&layout), &self.expected, &self.name);
        layout
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayoutGeometry {
    boxes: Vec<[f64; 4]>,
    routes: Vec<Vec<[f64; 2]>>,
    node_labels: Vec<NodeLabels>,
    edge_labels: Vec<EdgeLabels>,
}

fn assert_geometry(actual: &LayoutGeometry, expected: &LayoutGeometry, name: &str) {
    assert_eq!(actual.boxes, expected.boxes, "{name}");
    assert_eq!(actual.routes, expected.routes, "{name}");
    assert_eq!(actual.node_labels, expected.node_labels, "{name}");
    assert_eq!(actual.edge_labels, expected.edge_labels, "{name}");
}

#[test]
fn outside_captions_clear_neighbor_ranks_and_branches() {
    assert_layouts("TestTreeCaptionsClearNeighboringRanksAndBranches", 16);
}

#[test]
fn opposing_outside_icons_have_clear_space() {
    assert_layouts("TestTreeSpacingClearsOpposingOutsideIcons", 4);
}

#[test]
fn vertical_branches_use_upright_endpoint_captions() {
    assert_layouts(
        "TestTreeVerticalBranchSpacingUsesUprightEndpointCaptions",
        4,
    );
}

#[test]
fn endpoint_caption_clears_the_taller_sibling() {
    assert_layouts("TestTreeEndpointCaptionClearsTallerSibling", 2);
}

#[test]
fn branch_end_captions_stay_distinct() {
    assert_layouts("TestTreeBranchEndCaptionsStayDistinct", 2);
}

#[test]
fn annotated_tree_keeps_captions_outside_the_source() {
    assert_layouts("TestAnnotatedTreeKeepsCaptionOutsideSource", 1);
}

#[test]
fn fan_keeps_routes_when_captions_outnumber_ports() {
    assert_layouts("TestTreeFanKeepsRoutesWhenCaptionsOutnumberPorts", 1);
}

#[test]
fn incoming_fan_routes_have_no_zero_length_segments() {
    assert_layouts("TestIncomingTreeFanRendersWithoutZeroLengthSegments", 3);
}

#[test]
fn port_search_keeps_clear_endpoint_captions() {
    assert_layouts("TestTreePortSearchPreservesClearEndpointCaptions", 3);
}

#[test]
fn port_search_keeps_straightened_branches() {
    assert_layouts("TestTreePortSearchPreservesStraightenedBranches", 1);
}
