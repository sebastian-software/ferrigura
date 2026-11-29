// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,adapter_validate}.go.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{
    AuthoredObjectConstraints, AuthoredObjectError, MAX_COORDINATE,
    geometry::{AuthoredStyle, Coordinate, valid_coordinate, validate_text_dimensions},
};
use crate::positioned_routes::RouteUpdate;
use crate::{
    Error, Point,
    layout_graph::{
        Label, MAX_EDGES, allocate_ids, edge_key, fnv32,
        source_views::{
            AuthoredStepEdge, EdgeEndpointLabels, EdgeLabelState, EdgeRouteMetadata, GraphArena,
            SequenceEdgeFacts, SourceEdgeStyle, source_anchor_position, source_edge_anchor,
        },
    },
    limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS},
    route_output::Anchor,
};

#[cfg(test)]
mod transaction_tests;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthoredEdge {
    from: Option<EdgeEndpoint>,
    to: Option<EdgeEndpoint>,
    #[serde(default)]
    index: i64,
    #[serde(default)]
    arrows: [bool; 2],
    #[serde(default)]
    heads: [Option<Arrowhead>; 2],
    #[serde(default)]
    columns: [Option<i64>; 2],
    #[serde(default)]
    label: String,
    #[serde(default)]
    label_size: [i64; 2],
    label_position: Option<i8>,
    label_percentage: Option<Coordinate>,
    #[serde(default)]
    style: AuthoredStyle,
    #[serde(default)]
    route: Vec<Option<[Coordinate; 2]>>,
    #[serde(default)]
    is_curve: bool,
    #[serde(default)]
    has_icon: bool,
    #[serde(default)]
    has_tooltip: bool,
    #[serde(default)]
    has_link: bool,
    #[serde(default)]
    has_classes: bool,
    #[serde(default)]
    z_index: i64,
}

pub(crate) struct AuthoredRouteUpdate {
    points: Vec<Option<[Coordinate; 2]>>,
    is_curve: bool,
    label: Option<(i8, Option<Coordinate>)>,
    destination: Option<EdgeEndpoint>,
}

impl AuthoredRouteUpdate {
    fn new(
        points: Vec<Point>,
        is_curve: bool,
        label: Option<crate::PositionedRouteLabel>,
        attached_destination: Option<usize>,
    ) -> Self {
        Self {
            points: points
                .into_iter()
                .map(|point| Some([Coordinate::Number(point.x), Coordinate::Number(point.y)]))
                .collect(),
            is_curve,
            label: label.map(|label| {
                (
                    source_anchor_position(label.anchor),
                    label.percentage.map(Coordinate::Number),
                )
            }),
            destination: attached_destination.map(|slot| EdgeEndpoint::Object { slot }),
        }
    }
}

/// Current geometry in authored endpoint order.
#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthoredRouteState {
    pub points: Vec<Option<Point>>,
    pub is_curve: bool,
    pub label_position: Option<i8>,
    pub label_percentage: Option<f64>,
    pub destination: Option<AuthoredRouteDestination>,
    pub columns: [Option<i64>; 2],
}

/// The authored graph's object slot or the identity of a detached lifeline.
#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum AuthoredRouteDestination {
    Object(usize),
    Detached(String),
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum EdgeEndpoint {
    Object {
        slot: usize,
    },
    Detached {
        id: String,
        #[serde(default)]
        has_graph: bool,
        #[serde(default)]
        has_parent: bool,
        #[serde(default)]
        has_box: bool,
    },
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Arrowhead {
    shape: String,
    label: String,
    label_size: [i64; 2],
    style: AuthoredStyle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AuthoredEdgeError {
    Cancelled,
    EdgeCount,
    RepeatedEdge,
    NilEdge,
    NilEndpoint,
    NegativeLabelSize,
    LabelSizeRange,
    InvalidStyle(AuthoredObjectError),
    InvalidLabelPosition,
    InvalidLabelPercentage,
    InvalidSourceArrowhead,
    InvalidDestinationArrowhead,
    InvalidSourceArrowheadStyle(AuthoredObjectError),
    InvalidDestinationArrowheadStyle(AuthoredObjectError),
    NegativeSourceArrowheadLabelSize,
    NegativeDestinationArrowheadLabelSize,
    SourceArrowheadLabelSizeRange,
    DestinationArrowheadLabelSizeRange,
    SourceOutsideTree,
    DestinationOutsideTree,
    SourceColumnOnNonTable,
    DestinationColumnOnNonTable,
    SourceColumnRange,
    DestinationColumnRange,
    RoutePointCount,
    SingleRoutePoint,
    NilRoutePoint,
    RouteXRange,
    RouteYRange,
    DegenerateRoute,
    MinimumSizeRange,
    InvalidTopology,
}

#[derive(Serialize)]
pub(crate) struct AuthoredLifeline {
    pub(crate) edge_slot: usize,
    pub(crate) actor_slot: usize,
    pub(crate) destination_id: String,
}

struct BoundEdge<'a> {
    input: &'a AuthoredEdge,
    endpoints: [usize; 2],
    columns: [Option<usize>; 2],
    route: Vec<Point>,
    lifeline: Option<&'a str>,
    key: String,
    minimum: [f64; 2],
}

impl GraphArena {
    /// Bind D2 edge references in authored order. A generated lifeline is a
    /// self-loop internally, with the original destination retained for export.
    pub(crate) fn bind_source_authored_edges(
        &mut self,
        objects: &[AuthoredObjectConstraints],
        edges: &[AuthoredEdge],
        order: &[Option<usize>],
        positioned: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<AuthoredLifeline>, AuthoredEdgeError> {
        use AuthoredEdgeError as E;

        if order.len() > MAX_EDGES {
            return Err(E::EdgeCount);
        }
        let mut slots = vec![None; objects.len()];
        for (slot, node) in self.ordered_graph.nodes.iter().enumerate() {
            let object = slots.get_mut(node.input_index).ok_or(E::InvalidTopology)?;
            if object.replace(slot).is_some() {
                return Err(E::InvalidTopology);
            }
        }
        let slots = slots
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or(E::InvalidTopology)?;

        let mut seen = HashSet::with_capacity(order.len());
        let mut bound = Vec::with_capacity(order.len());
        let mut route_points = 0;
        for edge in order {
            check(cancellation)?;
            let handle = edge.ok_or(E::NilEdge)?;
            let edge = edges.get(handle).ok_or(E::NilEdge)?;
            if !seen.insert(handle) {
                return Err(E::RepeatedEdge);
            }
            bound.push(edge.prepare(self, objects, &slots, &mut route_points, cancellation)?);
        }
        let ids = allocate_ids(bound.iter().map(|edge| edge.key.as_bytes()), || {
            check(cancellation).map_err(|_| Error::Cancelled)
        })
        .map_err(|error| {
            if matches!(error, Error::Cancelled) {
                E::Cancelled
            } else {
                E::InvalidTopology
            }
        })?;
        for edge in &mut bound {
            check(cancellation)?;
            edge.minimum = edge.input.minimum_size()?;
        }
        if bound.len() != self.ordered_graph.edges.len() {
            return Err(E::InvalidTopology);
        }

        let mut lifelines = Vec::new();
        self.edge_routes.clear();
        self.edge_labels.clear();
        self.edge_columns.clear();
        self.edge_endpoint_labels.clear();
        self.edge_arrowheads.clear();
        self.edge_route_metadata.clear();
        for node in &mut self.ordered_graph.nodes {
            node.incident_edges.clear();
        }
        for (slot, (edge, id)) in bound.into_iter().zip(ids).enumerate() {
            if let Some(lifeline) = edge.install(self, slot, id, positioned) {
                lifelines.push(lifeline);
            }
        }
        Ok(lifelines)
    }
}

impl BoundEdge<'_> {
    fn install(
        self,
        arena: &mut GraphArena,
        slot: usize,
        id: i64,
        positioned: bool,
    ) -> Option<AuthoredLifeline> {
        let BoundEdge {
            input,
            endpoints: [from, to],
            columns,
            route,
            lifeline,
            key,
            minimum,
        } = self;
        let record = &mut arena.ordered_graph.edges[slot];
        record.absolute_id = key;
        record.id = id;
        record.from = from;
        record.to = to;
        record.reversed_for_layout = input.reversed();
        record.border_radius = input.style.border_radius().map(str::to_owned);
        let zero_opacity = input.style.has_zero_opacity();
        [record.min_width, record.min_height] = if zero_opacity { [0.0; 2] } else { minimum };
        record.label = (!input.label.is_empty()).then(|| Label {
            text: input.label.clone(),
            width: text_size(input.label_size[0]),
            height: text_size(input.label_size[1]),
        });
        let mut arrows = std::array::from_fn(|end| {
            arrowhead(input.arrows[end], input.heads[end].as_ref()).to_owned()
        });
        let mut heads = input.heads.each_ref().map(Option::as_ref);
        if input.reversed() {
            arrows.reverse();
            heads.reverse();
        }
        record.source_arrow = arrows[0] != "none";
        record.target_arrow = arrows[1] != "none";
        let nonstandard_arrowhead = arrows
            .iter()
            .any(|head| !matches!(head.as_str(), "" | "none" | "triangle"));
        arena.edge_arrowheads.insert(slot, arrows);

        let labels = heads.map(|head| head.filter(|head| !head.label.is_empty()));
        let endpoint = EdgeEndpointLabels::from_authored(
            labels.map(|label| label.map(|label| label.label_size.map(text_size))),
            input.style.stroke_width(),
            labels.map(|label| label.map(|label| label.label.as_str())),
        );
        if endpoint.size.iter().any(Option::is_some) || endpoint.stroke_width.is_some() {
            arena.edge_endpoint_labels.insert(slot, endpoint);
        }
        arena.edge_route_metadata.insert(
            slot,
            EdgeRouteMetadata {
                endpoint_text: labels.map(|label| label.map(|label| label.label.clone())),
                appearance: input.style.route_appearance(),
                ..EdgeRouteMetadata::default()
            },
        );
        let style = input.style.to_source_edge_style();
        arena.sequence_edge_facts.insert(
            slot,
            SequenceEdgeFacts {
                keep_explicit: input.has_icon
                    || input.has_tooltip
                    || input.has_link
                    || input.has_classes
                    || input.heads.iter().any(Option::is_some)
                    || input.z_index != 0,
                invisible: zero_opacity || input.style.has_transparent_stroke(),
                table_column: columns.iter().any(Option::is_some),
                arrow_captioned: labels.iter().any(Option::is_some),
                styled: style != SourceEdgeStyle::default(),
                nonstandard_arrowhead,
            },
        );
        arena.set_source_edge_style(slot, style);
        if columns.iter().any(Option::is_some) {
            arena.edge_columns.insert(slot, columns);
        }
        if positioned {
            if !route.is_empty() {
                arena.edge_routes.insert(slot, route);
            }
            if let Some(label) = input.label_placement() {
                arena.edge_labels.insert(slot, label);
            }
        }
        arena.ordered_graph.nodes[from].incident_edges.push(slot);
        if from != to {
            arena.ordered_graph.nodes[to].incident_edges.push(slot);
        }
        lifeline.map(|destination_id| AuthoredLifeline {
            edge_slot: slot,
            actor_slot: from,
            destination_id: destination_id.to_owned(),
        })
    }
}

impl AuthoredEdge {
    pub(crate) fn is_plain_loop_on(&self, object: usize) -> bool {
        [self.from.as_ref(), self.to.as_ref()].into_iter().all(
            |endpoint| matches!(endpoint, Some(EdgeEndpoint::Object { slot }) if *slot == object),
        ) && self.arrows[0] != self.arrows[1]
            && self.heads.iter().all(Option::is_none)
            && !self.has_classes
            && self.label.is_empty()
            && !self.has_tooltip
            && !self.has_link
            && !self.has_icon
            && self.style.is_plain()
    }

    pub(crate) fn permits_route_refinement(&self) -> bool {
        !self.has_icon
            && !self.has_tooltip
            && !self.has_link
            && self.z_index == 0
            && self.style.permits_edge_refinement()
    }

    pub(crate) fn prepare_source_route_update(
        update: RouteUpdate,
        attached_destination: Option<usize>,
    ) -> AuthoredRouteUpdate {
        AuthoredRouteUpdate::new(
            update.points,
            update.is_curve,
            update.label,
            attached_destination,
        )
    }

    pub(crate) fn apply_source_route_update(&mut self, update: AuthoredRouteUpdate) {
        self.route = update.points;
        self.is_curve = update.is_curve;
        if let Some((position, percentage)) = update.label {
            self.label_position = Some(position);
            self.label_percentage = percentage;
        }
        if let Some(destination) = update.destination {
            self.to = Some(destination);
        }
    }

    pub(crate) fn prepare_source_layout_update(
        edge: crate::layout_graph::SourceEdgeGeometry,
    ) -> (AuthoredRouteUpdate, Option<[i64; 2]>) {
        let size = edge
            .caption
            .as_ref()
            .map(|caption| caption.size.map(i64::from));
        let update = AuthoredRouteUpdate::new(
            edge.geometry.points,
            edge.is_curve,
            edge.caption.map(|caption| crate::PositionedRouteLabel {
                anchor: caption.anchor,
                percentage: Some(caption.percentage),
            }),
            None,
        );
        (update, size)
    }

    pub(crate) fn apply_source_layout_update(
        &mut self,
        (route, size): (AuthoredRouteUpdate, Option<[i64; 2]>),
    ) {
        self.apply_source_route_update(route);
        if let Some(size) = size {
            self.label_size = size;
        }
    }

    pub(crate) fn board_endpoints(&self) -> Option<[usize; 2]> {
        Some([
            object_index(self.from.as_ref()?)?,
            object_index(self.to.as_ref()?)?,
        ])
    }

    pub(crate) fn board_arrows(&self) -> [bool; 2] {
        self.arrows
    }

    pub(crate) fn step_metadata(&self) -> AuthoredStepEdge {
        AuthoredStepEdge {
            tooltip: self.has_tooltip,
            link: self.has_link,
            icon: self.has_icon,
            classes: self.has_classes,
            arrowhead_attributes: self.heads.each_ref().map(Option::is_some),
            z_index: self.z_index,
            styled: self.style.to_source_edge_style() != SourceEdgeStyle::default(),
            opacity: self.style.step_opacity(),
            stroke: self.style.stroke().cloned(),
        }
    }

    pub(crate) fn board_index(&self) -> i64 {
        self.index
    }

    pub(crate) fn matches_moved_board_edge(&self, previous: &Self) -> bool {
        self.is_curve == previous.is_curve
            && self.label == previous.label
            && self.label_size == previous.label_size
            && self
                .heads
                .iter()
                .chain(&previous.heads)
                .all(Option::is_none)
            && self.columns == previous.columns
            && (self.label.is_empty()
                || self.label_position == previous.label_position
                    && self.label_percentage.as_ref().map(Coordinate::value)
                        == previous.label_percentage.as_ref().map(Coordinate::value))
    }

    pub(crate) fn board_identity(&self, source: &[&str], target: &[&str]) -> String {
        edge_key(source, target, self.arrows[0], self.arrows[1], self.index)
    }

    pub(crate) fn board_leaf_supported(&self) -> bool {
        self.board_group_supported()
            && self
                .style
                .step_stroke_width()
                .is_none_or(|width| width.tween_offset == 0.0)
            && !super::geometry::paint_is_clear(self.style.stroke().map(String::as_str))
    }

    pub(crate) fn board_group_supported(&self) -> bool {
        self.permits_route_refinement()
            && self.label.is_empty()
            && !self.is_curve
            && self.heads.iter().all(Option::is_none)
            && !self.style.board_hidden()
    }

    pub(crate) fn set_board_route(&mut self, route: Vec<Point>) {
        self.route = route
            .into_iter()
            .map(|point| Some([Coordinate::Number(point.x), Coordinate::Number(point.y)]))
            .collect();
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn stroke_scalar(&self) -> Option<&str> {
        self.style.stroke().map(String::as_str)
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn stroke_identity(&self) -> Option<(*const String, usize)> {
        self.style
            .stroke()
            .map(|stroke| (std::ptr::from_ref(stroke), stroke.as_ptr().addr()))
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn source_label_size(&self) -> [i64; 2] {
        self.label_size
    }

    pub(crate) fn attach_source_destination(&mut self, slot: usize) {
        self.to = Some(EdgeEndpoint::Object { slot });
    }

    pub(crate) fn source_route_state(&self) -> AuthoredRouteState {
        AuthoredRouteState {
            points: self
                .route
                .iter()
                .map(|point| {
                    point.as_ref().map(|[x, y]| Point {
                        x: x.value(),
                        y: y.value(),
                    })
                })
                .collect(),
            is_curve: self.is_curve,
            label_position: self.label_position,
            label_percentage: self.label_percentage.as_ref().map(Coordinate::value),
            destination: self.to.as_ref().map(|to| match to {
                EdgeEndpoint::Object { slot } => AuthoredRouteDestination::Object(*slot),
                EdgeEndpoint::Detached { id, .. } => AuthoredRouteDestination::Detached(id.clone()),
            }),
            columns: self.columns,
        }
    }

    pub(crate) fn authored_storage_identity(&self) -> (usize, Option<usize>) {
        let destination = self.to.as_ref().and_then(|endpoint| match endpoint {
            EdgeEndpoint::Detached { id, .. } => Some(id.as_ptr().addr()),
            EdgeEndpoint::Object { .. } => None,
        });
        (self.route.as_ptr().addr(), destination)
    }

    fn prepare<'a>(
        &'a self,
        arena: &GraphArena,
        objects: &[AuthoredObjectConstraints],
        slots: &[usize],
        route_points: &mut usize,
        cancellation: Cancellation<'_>,
    ) -> Result<BoundEdge<'a>, AuthoredEdgeError> {
        use AuthoredEdgeError as E;
        let from = self.from.as_ref().ok_or(E::NilEndpoint)?;
        let to = self.to.as_ref().ok_or(E::NilEndpoint)?;
        self.validate_decorations()?;

        let from = object_index(from)
            .filter(|&slot| slot < slots.len())
            .ok_or(E::SourceOutsideTree)?;
        let (to, lifeline) = match object_index(to).filter(|&slot| slot < slots.len()) {
            Some(slot) => (slot, None),
            None => (
                from,
                self.lifeline(&objects[from].id)
                    .ok_or(E::DestinationOutsideTree)
                    .map(Some)?,
            ),
        };
        let from_column = validate_column(
            Some(&objects[from]),
            self.columns[0],
            E::SourceColumnOnNonTable,
            E::SourceColumnRange,
        )?;
        let to_column = validate_column(
            lifeline.is_none().then_some(&objects[to]),
            self.columns[1],
            E::DestinationColumnOnNonTable,
            E::DestinationColumnRange,
        )?;
        let route = self.validate_route(route_points, cancellation)?;
        let [from, to] = [slots[from], slots[to]];
        let path = |slot: usize| {
            let mut ids: Vec<_> =
                std::iter::successors(Some(slot), |&slot| arena.ordered_graph.nodes[slot].parent)
                    .map(|slot| {
                        objects[arena.ordered_graph.nodes[slot].input_index]
                            .id
                            .as_str()
                    })
                    .collect();
            ids.reverse();
            ids
        };
        let key = edge_key(
            &path(from),
            &path(to),
            self.arrows[0],
            self.arrows[1],
            self.index,
        );
        let mut binding = BoundEdge {
            input: self,
            endpoints: [from, to],
            columns: [from_column, to_column],
            route,
            lifeline,
            key,
            minimum: [0.0; 2],
        };
        if self.reversed() {
            binding.endpoints.reverse();
            binding.columns.reverse();
            binding.route.reverse();
        }
        Ok(binding)
    }

    pub(crate) fn repeat_missing_route_points(&mut self, count: usize) {
        self.route
            .resize_with(count.min(MAX_POSITIONED_ROUTE_POINTS + 1), || None);
    }

    fn validate_decorations(&self) -> Result<(), AuthoredEdgeError> {
        use AuthoredEdgeError as E;

        validate_text_dimensions(self.label_size).map_err(|error| {
            if error == AuthoredObjectError::NegativeLabelSize {
                E::NegativeLabelSize
            } else {
                E::LabelSizeRange
            }
        })?;
        self.style.validate().map_err(E::InvalidStyle)?;
        if self
            .label_position
            .is_some_and(|position| source_edge_anchor(position).is_none())
        {
            return Err(E::InvalidLabelPosition);
        }
        if self
            .label_percentage
            .as_ref()
            .is_some_and(|value| !(0.0..=1.0).contains(&value.value()))
        {
            return Err(E::InvalidLabelPercentage);
        }
        for (end, head) in self.heads.iter().enumerate() {
            let Some(head) = head else {
                continue;
            };
            let source = end == 0;
            if !matches!(
                head.shape.as_str(),
                "" | "none"
                    | "arrow"
                    | "triangle"
                    | "diamond"
                    | "circle"
                    | "box"
                    | "cross"
                    | "cf-one"
                    | "cf-many"
                    | "cf-one-required"
                    | "cf-many-required"
            ) {
                return Err(if source {
                    E::InvalidSourceArrowhead
                } else {
                    E::InvalidDestinationArrowhead
                });
            }
            head.style.validate().map_err(if source {
                E::InvalidSourceArrowheadStyle
            } else {
                E::InvalidDestinationArrowheadStyle
            })?;
            validate_text_dimensions(head.label_size).map_err(|error| match (source, error) {
                (true, AuthoredObjectError::NegativeLabelSize) => {
                    E::NegativeSourceArrowheadLabelSize
                }
                (false, AuthoredObjectError::NegativeLabelSize) => {
                    E::NegativeDestinationArrowheadLabelSize
                }
                (true, _) => E::SourceArrowheadLabelSizeRange,
                (false, _) => E::DestinationArrowheadLabelSizeRange,
            })?;
        }
        Ok(())
    }

    fn validate_route(
        &self,
        points: &mut usize,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<Point>, AuthoredEdgeError> {
        use AuthoredEdgeError as E;

        if self.route.len() > MAX_POSITIONED_ROUTE_POINTS - *points {
            return Err(E::RoutePointCount);
        }
        if self.route.len() == 1 {
            return Err(E::SingleRoutePoint);
        }
        *points += self.route.len();
        let mut route = Vec::with_capacity(self.route.len());
        for (index, values) in self.route.iter().enumerate() {
            if index.is_multiple_of(256) {
                check(cancellation)?;
            }
            let [x, y] = values
                .as_ref()
                .ok_or(E::NilRoutePoint)?
                .each_ref()
                .map(Coordinate::value);
            if !valid_coordinate(x) {
                return Err(E::RouteXRange);
            }
            if !valid_coordinate(y) {
                return Err(E::RouteYRange);
            }
            let point = Point { x, y };
            if route.last() == Some(&point) {
                return Err(E::DegenerateRoute);
            }
            route.push(point);
        }
        Ok(route)
    }

    fn minimum_size(&self) -> Result<[f64; 2], AuthoredEdgeError> {
        let padding = self
            .heads
            .iter()
            .flatten()
            .filter(|head| !head.label.is_empty())
            .map(|head| head.label_size[0].max(head.label_size[1]) + 5)
            .sum::<i64>();
        let minimum = self.label_size.map(|size| size + padding + 10);
        if minimum
            .into_iter()
            .any(|size| size > i64::from(MAX_COORDINATE))
        {
            return Err(AuthoredEdgeError::MinimumSizeRange);
        }
        Ok(minimum.map(text_size))
    }

    fn reversed(&self) -> bool {
        self.arrows[0] && !self.arrows[1]
    }

    fn lifeline(&self, actor: &str) -> Option<&str> {
        let Some(EdgeEndpoint::Detached {
            id,
            has_graph: false,
            has_parent: false,
            has_box: false,
        }) = &self.to
        else {
            return None;
        };
        if self.arrows != [false; 2] || self.heads.iter().any(Option::is_some) {
            return None;
        }
        let prefix = format!("{actor}-lifeline-end");
        (id.as_str() == format!("{prefix}-{}", fnv32(prefix.as_bytes()))).then_some(id)
    }

    fn label_placement(&self) -> Option<EdgeLabelState> {
        if self.label.is_empty() {
            return None;
        }
        let mut anchor = source_edge_anchor(self.label_position?)?;
        let mut percentage = self
            .label_percentage
            .as_ref()
            .map_or(0.0, Coordinate::value);
        if self.reversed() {
            anchor = anchor.mirrored();
            if self.label_percentage.is_some()
                || matches!(
                    anchor,
                    Anchor::UnlockedTop | Anchor::UnlockedMiddle | Anchor::UnlockedBottom
                )
            {
                percentage = 1.0 - percentage;
            }
        }
        Some(EdgeLabelState {
            anchor: Some(anchor),
            percentage,
            fixed: false,
        })
    }
}

fn validate_column(
    object: Option<&AuthoredObjectConstraints>,
    column: Option<i64>,
    non_table: AuthoredEdgeError,
    range: AuthoredEdgeError,
) -> Result<Option<usize>, AuthoredEdgeError> {
    column
        .map(|column| {
            let count = object
                .and_then(|object| object.geometry.as_ref())
                .and_then(|geometry| geometry.sql_columns)
                .ok_or(non_table)?;
            let column = usize::try_from(column).map_err(|_| range)?;
            if column >= count {
                return Err(range);
            }
            Ok(column)
        })
        .transpose()
}

fn object_index(endpoint: &EdgeEndpoint) -> Option<usize> {
    match endpoint {
        EdgeEndpoint::Object { slot } => Some(*slot),
        EdgeEndpoint::Detached { .. } => None,
    }
}

fn arrowhead(enabled: bool, head: Option<&Arrowhead>) -> &str {
    if !enabled {
        return "none";
    }
    let Some(head) = head else {
        return "triangle";
    };
    match (head.shape.as_str(), head.style.filled()) {
        ("diamond", Some(true)) => "filled-diamond",
        ("circle", Some(true)) => "filled-circle",
        ("box", Some(true)) => "filled-box",
        ("" | "triangle", Some(false)) => "unfilled-triangle",
        ("", _) => "triangle",
        (shape, _) => shape,
    }
}

fn text_size(size: i64) -> f64 {
    f64::from(i32::try_from(size).expect("label dimensions were validated"))
}

fn check(cancellation: Cancellation<'_>) -> Result<(), AuthoredEdgeError> {
    if cancellation.reason().is_some() {
        return Err(AuthoredEdgeError::Cancelled);
    }
    Ok(())
}
