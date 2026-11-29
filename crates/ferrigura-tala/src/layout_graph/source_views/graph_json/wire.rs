// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/{representation,direction}.go.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, de, ser::SerializeMap};
use serde_json::value::RawValue;

use crate::{Point, layout_graph::Direction, route_output::Anchor};

pub(super) type Id = i64;

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Graph {
    #[serde(deserialize_with = "null_default")]
    pub(super) nodes: Vec<Node>,
    #[serde(deserialize_with = "null_default")]
    pub(super) edges: Vec<Edge>,
    #[serde(rename = "CellSize", alias = "cellSize")]
    pub(super) cell_size: f64,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) is_root_hierarchy: bool,
    #[serde(deserialize_with = "null_default")]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) containers: BTreeMap<Id, Vec<Id>>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "null_default"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) hubs: BTreeMap<Id, Vec<Id>>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "null_default"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) clusters: BTreeMap<Id, Cluster>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "null_default"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) sequences: BTreeMap<Id, Sequence>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "null_default"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) cluster_vessels: BTreeMap<Id, Node>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "null_default"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) sequence_vessels: BTreeMap<Id, Node>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_forest"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) trees: BTreeMap<Id, Vec<Tree>>,
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "null_default"
    )]
    pub(super) hierarchies: Vec<Hierarchy>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "null_default"
    )]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) directions: BTreeMap<Id, String>,
    pub(super) crossing_cost: f64,
    pub(super) turn_cost: f64,
    pub(super) non_center_port_cost: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Node {
    pub(super) id: Id,
    #[serde(rename = "d2id", skip_serializing_if = "Option::is_none")]
    pub(super) d2_id: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) is_invisible: bool,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) top_left: Option<WirePoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) fixed_top_left: Option<WirePoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) desired_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) desired_height: Option<f64>,
    #[serde(skip_serializing_if = "absent_or_empty")]
    pub(super) nears: Option<Vec<Id>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) font_size: Option<i64>,
    pub(super) shape_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) label: Option<Label>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) icon: Option<Icon>,
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) num_columns: i64,
    #[serde(rename = "is3D", alias = "is3d", skip_serializing_if = "is_false")]
    pub(super) is_3d: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) is_multiple: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) force_hierarchy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) step_paint: Option<StepPaint>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Edge {
    pub(super) id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) original_id: Option<Id>,
    #[serde(rename = "d2id", skip_serializing_if = "Option::is_none")]
    pub(super) d2_id: Option<String>,
    pub(super) from: Id,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) is_invisible: bool,
    pub(super) to: Id,
    pub(super) points: Option<Vec<Option<WirePoint>>>,
    pub(super) min_width: i64,
    pub(super) min_height: i64,
    pub(super) label_percentage: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) label: Option<Label>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) from_table_column_index: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) to_table_column_index: Option<i64>,
    pub(super) style: Style,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) reversed_for_layout: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) keep_explicit: bool,
    pub(super) source_arrowhead: String,
    pub(super) target_arrowhead: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) source_arrowhead_label: Option<Label>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) target_arrowhead_label: Option<Label>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct WirePoint {
    #[serde(alias = "X")]
    pub(super) x: f64,
    #[serde(alias = "Y")]
    pub(super) y: f64,
}

impl From<Point> for WirePoint {
    fn from(p: Point) -> Self {
        Self { x: p.x, y: p.y }
    }
}

impl From<WirePoint> for Point {
    fn from(p: WirePoint) -> Self {
        Self { x: p.x, y: p.y }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
pub(super) struct Label {
    #[serde(alias = "text")]
    pub(super) text: String,
    #[serde(alias = "position")]
    pub(super) position: String,
    #[serde(alias = "width")]
    pub(super) width: f64,
    #[serde(alias = "height")]
    pub(super) height: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
pub(super) struct Icon {
    #[serde(alias = "position")]
    pub(super) position: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct StepPaint {
    pub(super) order: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub(super) z_index: i64,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) opaque: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::layout_graph) struct Scalar {
    #[serde(alias = "Value")]
    pub(in crate::layout_graph) value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::layout_graph) struct Style {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) opacity: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) stroke: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) fill: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) fill_pattern: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) stroke_width: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) stroke_dash: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) border_radius: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) shadow: Option<Scalar>,
    #[serde(rename = "3d", skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) three_dee: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) multiple: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) font: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) font_size: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) font_color: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) animated: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) bold: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) italic: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) underline: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) filled: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) double_border: Option<Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) text_transform: Option<Scalar>,
}

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
pub(super) struct Cluster {
    #[serde(alias = "nodes", deserialize_with = "null_default")]
    pub(super) nodes: Vec<Id>,
    #[serde(alias = "arrangement")]
    pub(super) arrangement: String,
    #[serde(alias = "desiredArrangement")]
    pub(super) desired_arrangement: String,
    #[serde(alias = "edgeAbductions", deserialize_with = "null_default")]
    pub(super) edge_abductions: Vec<Abduction>,
    #[serde(alias = "container")]
    pub(super) container: Id,
    #[serde(alias = "fixedSize")]
    pub(super) fixed_size: bool,
    #[serde(alias = "padding")]
    pub(super) padding: f64,
}

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
pub(super) struct Sequence {
    #[serde(alias = "nodes", deserialize_with = "null_default")]
    pub(super) nodes: Vec<Id>,
    #[serde(alias = "edgeAbductions", deserialize_with = "null_default")]
    pub(super) edge_abductions: Vec<Abduction>,
    #[serde(alias = "container")]
    pub(super) container: Id,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
pub(super) struct Abduction {
    #[serde(alias = "edge")]
    pub(super) edge: Id,
    #[serde(alias = "originallyFromNode")]
    pub(super) originally_from_node: Id,
    #[serde(alias = "originallyToNode")]
    pub(super) originally_to_node: Id,
    #[serde(alias = "currentFromNode")]
    pub(super) current_from_node: Id,
    #[serde(alias = "currentToNode")]
    pub(super) current_to_node: Id,
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Tree {
    pub(super) node: Node,
    pub(super) children: Vec<Tree>,
    pub(super) sentinel_edge: Edge,
    pub(super) orientation: i64,
}

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
pub(super) struct Hierarchy {
    #[serde(alias = "levels", deserialize_with = "null_default")]
    #[serde(serialize_with = "ordered_ids")]
    pub(super) levels: BTreeMap<Id, i64>,
}

// A tree can have 256 levels in the engine. Its JSON alternates objects and
// arrays, so deserialize the structure with explicit frames instead of relying
// on a recursive JSON visitor's shallower call-stack limit.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields, rename_all = "PascalCase")]
struct TreeLayer<'a> {
    #[serde(alias = "node")]
    node: Node,
    #[serde(alias = "children", borrow, deserialize_with = "null_default")]
    children: Vec<&'a RawValue>,
    #[serde(alias = "sentinelEdge")]
    sentinel_edge: Edge,
    #[serde(alias = "orientation")]
    orientation: i64,
}

fn deserialize_forest<'de, D>(input: D) -> Result<BTreeMap<Id, Vec<Tree>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = null_default::<_, BTreeMap<Id, Option<Vec<&RawValue>>>>(input)?;
    raw.into_iter()
        .map(|(id, roots)| {
            let roots = roots
                .into_iter()
                .flatten()
                .map(deserialize_tree)
                .collect::<Result<Vec<_>, _>>()?;
            Ok((id, roots))
        })
        .collect::<Result<_, serde_json::Error>>()
        .map_err(de::Error::custom)
}

fn deserialize_tree(raw: &RawValue) -> Result<Tree, serde_json::Error> {
    struct Frame<'a> {
        unvisited: std::vec::IntoIter<&'a RawValue>,
        tree: Tree,
    }
    fn frame(raw: &RawValue) -> Result<Frame<'_>, serde_json::Error> {
        let row = serde_json::from_str::<Option<TreeLayer<'_>>>(raw.get())?.unwrap_or_default();
        Ok(Frame {
            unvisited: row.children.into_iter(),
            tree: Tree {
                node: row.node,
                children: Vec::new(),
                sentinel_edge: row.sentinel_edge,
                orientation: row.orientation,
            },
        })
    }
    let mut stack = vec![frame(raw)?];
    loop {
        let current = stack.last_mut().expect("tree frame");
        if let Some(child) = current.unvisited.next() {
            stack.push(frame(child)?);
            continue;
        }
        let tree = stack.pop().expect("completed tree frame").tree;
        if let Some(parent) = stack.last_mut() {
            parent.tree.children.push(tree);
        } else {
            return Ok(tree);
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let mut children = std::mem::take(&mut self.children);
        while let Some(mut tree) = children.pop() {
            children.append(&mut tree.children);
        }
    }
}

pub(super) fn direction_name(direction: Option<Direction>) -> &'static str {
    match direction {
        Some(Direction::Top) => "up",
        Some(Direction::Right) => "right",
        Some(Direction::Bottom) => "down",
        Some(Direction::Left) => "left",
        None => "",
    }
}

pub(super) fn direction(value: &str) -> Option<Direction> {
    match value {
        "up" => Some(Direction::Top),
        "right" => Some(Direction::Right),
        "down" => Some(Direction::Bottom),
        "left" => Some(Direction::Left),
        _ => None,
    }
}

pub(super) fn orientation_num(direction: Direction) -> i64 {
    match direction {
        Direction::Top => 4,
        Direction::Right => 5,
        Direction::Bottom => 6,
        Direction::Left => 7,
    }
}

pub(super) fn orientation(value: i64) -> Option<Direction> {
    match value {
        4 => Some(Direction::Top),
        5 => Some(Direction::Right),
        6 => Some(Direction::Bottom),
        7 => Some(Direction::Left),
        _ => None,
    }
}

const POSITIONS: [&str; 37] = [
    "",
    "OUTSIDE_TOP_LEFT",
    "OUTSIDE_TOP_CENTER",
    "OUTSIDE_TOP_RIGHT",
    "OUTSIDE_LEFT_TOP",
    "OUTSIDE_LEFT_MIDDLE",
    "OUTSIDE_LEFT_BOTTOM",
    "OUTSIDE_RIGHT_TOP",
    "OUTSIDE_RIGHT_MIDDLE",
    "OUTSIDE_RIGHT_BOTTOM",
    "OUTSIDE_BOTTOM_LEFT",
    "OUTSIDE_BOTTOM_CENTER",
    "OUTSIDE_BOTTOM_RIGHT",
    "INSIDE_TOP_LEFT",
    "INSIDE_TOP_CENTER",
    "INSIDE_TOP_RIGHT",
    "INSIDE_MIDDLE_LEFT",
    "INSIDE_MIDDLE_CENTER",
    "INSIDE_MIDDLE_RIGHT",
    "INSIDE_BOTTOM_LEFT",
    "INSIDE_BOTTOM_CENTER",
    "INSIDE_BOTTOM_RIGHT",
    "BORDER_TOP_LEFT",
    "BORDER_TOP_CENTER",
    "BORDER_TOP_RIGHT",
    "BORDER_LEFT_TOP",
    "BORDER_LEFT_MIDDLE",
    "BORDER_LEFT_BOTTOM",
    "BORDER_RIGHT_TOP",
    "BORDER_RIGHT_MIDDLE",
    "BORDER_RIGHT_BOTTOM",
    "BORDER_BOTTOM_LEFT",
    "BORDER_BOTTOM_CENTER",
    "BORDER_BOTTOM_RIGHT",
    "UNLOCKED_TOP",
    "UNLOCKED_MIDDLE",
    "UNLOCKED_BOTTOM",
];

pub(super) fn position_name(code: i8) -> &'static str {
    usize::try_from(code)
        .ok()
        .and_then(|i| POSITIONS.get(i))
        .copied()
        .unwrap_or_default()
}

pub(super) fn position_code(name: &str) -> i8 {
    POSITIONS
        .iter()
        .position(|&value| value == name)
        .unwrap_or_default() as i8
}

pub(in crate::layout_graph) fn edge_anchor(code: i8) -> Option<Anchor> {
    match code {
        1 => Some(Anchor::OutsideTopLeft),
        2 => Some(Anchor::OutsideTopCenter),
        3 => Some(Anchor::OutsideTopRight),
        10 => Some(Anchor::OutsideBottomLeft),
        11 => Some(Anchor::OutsideBottomCenter),
        12 => Some(Anchor::OutsideBottomRight),
        16 => Some(Anchor::InsideMiddleLeft),
        17 => Some(Anchor::InsideMiddleCenter),
        18 => Some(Anchor::InsideMiddleRight),
        34 => Some(Anchor::UnlockedTop),
        35 => Some(Anchor::UnlockedMiddle),
        36 => Some(Anchor::UnlockedBottom),
        _ => None,
    }
}

pub(in crate::layout_graph) fn anchor_position(anchor: Anchor) -> i8 {
    match anchor {
        Anchor::OutsideTopLeft => 1,
        Anchor::OutsideTopCenter => 2,
        Anchor::OutsideTopRight => 3,
        Anchor::OutsideBottomLeft => 10,
        Anchor::OutsideBottomCenter => 11,
        Anchor::OutsideBottomRight => 12,
        Anchor::InsideMiddleLeft => 16,
        Anchor::InsideMiddleCenter => 17,
        Anchor::InsideMiddleRight => 18,
        Anchor::UnlockedTop => 34,
        Anchor::UnlockedMiddle => 35,
        Anchor::UnlockedBottom => 36,
    }
}

fn is_false(value: &bool) -> bool {
    !value
}
fn is_zero(value: &i64) -> bool {
    *value == 0
}
fn absent_or_empty<T>(values: &Option<Vec<T>>) -> bool {
    values.as_ref().is_none_or(Vec::is_empty)
}

fn null_default<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(input)?.unwrap_or_default())
}

fn ordered_ids<T: Serialize, S: serde::Serializer>(
    rows: &BTreeMap<Id, T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut ordered: Vec<_> = rows
        .iter()
        .map(|(id, value)| (id.to_string(), value))
        .collect();
    ordered.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    let mut output = serializer.serialize_map(Some(rows.len()))?;
    for (key, value) in ordered {
        output.serialize_entry(&key, value)?;
    }
    output.end()
}

impl Graph {
    pub(super) fn invalid_number(&self) -> Option<f64> {
        self.nodes
            .iter()
            .find_map(Node::invalid_number)
            .or_else(|| self.edges.iter().find_map(Edge::invalid_number))
            .or_else(|| invalid([self.cell_size]))
            .or_else(|| {
                self.clusters
                    .values()
                    .find_map(|cluster| invalid([cluster.padding]))
            })
            .or_else(|| {
                self.cluster_vessels
                    .values()
                    .chain(self.sequence_vessels.values())
                    .find_map(Node::invalid_number)
            })
            .or_else(|| {
                let mut stack: Vec<_> = self.trees.values().flatten().collect();
                while let Some(tree) = stack.pop() {
                    if let Some(value) = tree
                        .node
                        .invalid_number()
                        .or_else(|| tree.sentinel_edge.invalid_number())
                    {
                        return Some(value);
                    }
                    stack.extend(&tree.children);
                }
                None
            })
            .or_else(|| {
                invalid([
                    self.crossing_cost,
                    self.turn_cost,
                    self.non_center_port_cost,
                ])
            })
    }
}

impl Node {
    fn invalid_number(&self) -> Option<f64> {
        invalid([self.width, self.height])
            .or_else(|| self.top_left.and_then(WirePoint::invalid_number))
            .or_else(|| self.fixed_top_left.and_then(WirePoint::invalid_number))
            .or_else(|| {
                invalid(
                    [self.desired_width, self.desired_height]
                        .into_iter()
                        .flatten(),
                )
            })
            .or_else(|| self.label.as_ref().and_then(Label::invalid_number))
    }
}

impl Edge {
    fn invalid_number(&self) -> Option<f64> {
        self.points
            .iter()
            .flatten()
            .flatten()
            .find_map(|point| point.invalid_number())
            .or_else(|| invalid([self.label_percentage]))
            .or_else(|| {
                [
                    self.label.as_ref(),
                    self.source_arrowhead_label.as_ref(),
                    self.target_arrowhead_label.as_ref(),
                ]
                .into_iter()
                .flatten()
                .find_map(Label::invalid_number)
            })
    }
}

impl WirePoint {
    fn invalid_number(self) -> Option<f64> {
        invalid([self.x, self.y])
    }
}

impl Label {
    fn invalid_number(&self) -> Option<f64> {
        invalid([self.width, self.height])
    }
}

fn invalid(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    values.into_iter().find(|value| !value.is_finite())
}
