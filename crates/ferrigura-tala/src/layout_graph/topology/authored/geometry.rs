// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_validate.go.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Deserializer, de};

use super::{AuthoredObjectError as E, MAX_COORDINATE, paint};
use crate::ovg_seed::flat_search::Appearance;
use crate::{
    Point,
    layout_graph::{
        MAX_NODES,
        source_views::{
            AuthoredStepNode, GraphArena, SourceEdgeStyle, SourceStyleScalar, StepOpacity,
            StepStrokeWidth, StepTheme,
        },
    },
    ovg_seed::D2ShapeKind,
};

const HEADER_FONT_ADD: i64 = 4;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthoredObjectGeometry {
    #[serde(default, deserialize_with = "optional_pair")]
    size: Option<[f64; 2]>,
    #[serde(default, deserialize_with = "optional_pair")]
    top_left: Option<[f64; 2]>,
    #[serde(default)]
    label_size: [i64; 2],
    #[serde(default)]
    style: AuthoredStyle,
    label_position: Option<i8>,
    icon_position: Option<i8>,
    #[serde(default)]
    has_icon: bool,
    #[serde(default)]
    has_link: bool,
    #[serde(default)]
    has_tooltip: bool,
    text_font_size: i64,
    #[serde(default, rename = "layoutFontSize")]
    serialized_layout_font: bool,
    #[serde(skip)]
    layout_font: Option<AssignedFont>,
    #[serde(default)]
    has_class: bool,
    #[serde(default)]
    has_classes: bool,
    shape: Option<String>,
    #[serde(default)]
    sql_shape: bool,
    pub(super) sql_columns: Option<usize>,
    #[serde(default)]
    language: String,
    #[serde(default)]
    z_index: i64,
    #[serde(default)]
    is_grid: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct AuthoredStyle {
    opacity: Option<AuthoredOpacity>,
    stroke: Option<String>,
    fill: Option<String>,
    fill_pattern: Option<String>,
    stroke_width: Option<String>,
    stroke_width_tween_offset: f64,
    stroke_dash: Option<String>,
    border_radius: Option<String>,
    shadow: Option<String>,
    #[serde(alias = "3d")]
    three_dee: Option<String>,
    multiple: Option<String>,
    font: Option<String>,
    font_size: Option<AuthoredFontScalar>,
    font_color: Option<String>,
    animated: Option<String>,
    bold: Option<String>,
    italic: Option<String>,
    underline: Option<String>,
    filled: Option<String>,
    double_border: Option<String>,
    text_transform: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(from = "String")]
struct AuthoredFontScalar(Arc<Mutex<String>>);

impl From<String> for AuthoredFontScalar {
    fn from(value: String) -> Self {
        Self(Arc::new(Mutex::new(value)))
    }
}

impl AuthoredFontScalar {
    fn value(&self) -> String {
        self.0.lock().expect("font scalar lock").clone()
    }

    fn edit(&self, value: String) {
        *self.0.lock().expect("font scalar lock") = value;
    }
}

#[derive(Debug)]
struct AssignedFont {
    scalar: AuthoredFontScalar,
    value: String,
}

pub(crate) struct AuthoredObjectUpdate {
    top_left: [f64; 2],
    size: [f64; 2],
    label: Option<(i8, [i64; 2])>,
    icon_position: Option<i8>,
    font: Option<(i64, AuthoredFontUpdate)>,
}

enum AuthoredFontUpdate {
    InPlace(String),
    Replacement(AuthoredFontScalar),
}

/// Current authored D2 geometry after the layout transaction.
#[derive(Debug, PartialEq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthoredObjectState {
    pub top_left: Option<[f64; 2]>,
    pub size: Option<[f64; 2]>,
    pub label_position: Option<i8>,
    pub label_size: [i64; 2],
    pub icon_position: Option<i8>,
    pub font_size: Option<String>,
    pub layout_font_size: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthoredPaintState {
    pub(crate) fill_pattern: Option<String>,
    pub(crate) stroke_width: Option<i64>,
    pub(crate) stroke_width_offset: f64,
}

impl AuthoredObjectGeometry {
    pub(crate) fn step_metadata(&self, order: usize, text: &str, step: bool) -> AuthoredStepNode {
        AuthoredStepNode {
            step,
            order: i64::try_from(order).expect("object count is bounded") + 1,
            z_index: self.z_index,
            has_icon: self.has_icon,
            has_authored_text: Some(!text.is_empty()),
            opacity: self.style.step_opacity(),
            fill: paint::alpha(self.style.fill.as_deref()),
            stroke: paint::alpha(self.style.stroke.as_deref()),
            stroke_width: self.style.step_stroke_width(),
            fill_pattern: self.style.fill_pattern.clone(),
        }
    }

    pub(crate) fn paint_state(&self, theme: StepTheme, container: bool) -> AuthoredPaintState {
        let fill_pattern = self.style.fill_pattern.clone().or_else(|| {
            if theme.container_dots {
                container.then(|| "dots".to_owned())
            } else {
                theme.all_paper.then(|| "paper".to_owned())
            }
        });
        let width = self.style.step_stroke_width();
        AuthoredPaintState {
            fill_pattern,
            stroke_width: width.map(|width| width.integer),
            stroke_width_offset: width.map_or(0.0, |width| width.tween_offset),
        }
    }

    pub(crate) fn is_plain_loop_text(&self) -> bool {
        self.shape.as_deref() == Some("text")
            && self.language.is_empty()
            && self.label_position.is_none()
            && !self.has_classes
            && !self.has_icon
            && !self.has_tooltip
            && !self.has_link
            && self.style.is_plain_except_font()
    }

    pub(crate) fn board_box(&self) -> Option<[f64; 4]> {
        let [x, y] = self.top_left?;
        let [width, height] = self.size?;
        Some([x, y, width, height])
    }

    pub(crate) fn set_board_box(&mut self, [x, y, width, height]: [f64; 4]) {
        self.top_left = Some([x, y]);
        self.size = Some([width, height]);
    }

    pub(crate) fn board_has_own_layout(&self) -> bool {
        self.is_grid || self.shape.as_deref() == Some("sequence_diagram")
    }

    pub(crate) fn board_shape(&self) -> &str {
        self.shape.as_deref().unwrap_or_default()
    }

    pub(crate) fn board_visible(&self, label: &str, has_pattern: bool) -> bool {
        let plain_text = self.board_shape() == "text" && self.language.is_empty();
        !self.style.board_hidden()
            && (self.has_icon
                || !plain_text && !self.style.board_unpainted(has_pattern)
                || !label.trim().is_empty() && !paint_is_clear(self.style.font_color.as_deref()))
    }

    pub(crate) fn board_label_size(&self) -> [i64; 2] {
        self.label_size
    }

    pub(crate) fn board_decoration(&self) -> [Option<i8>; 2] {
        [self.label_position, self.icon_position]
    }

    pub(crate) fn board_leaf_supported(&self, pattern: bool, label: &str) -> bool {
        !self.style.board_unpainted(pattern)
            || !label.trim().is_empty() && !paint_is_clear(self.style.font_color.as_deref())
    }

    pub(crate) fn board_group_supported(&self, container: bool, [width, height]: [f64; 2]) -> bool {
        let [label_width, label_height] = self.label_size;
        matches!(self.board_shape(), "" | "rectangle" | "square")
            && self.language.is_empty()
            && self.z_index == 0
            && !self.style.board_hidden()
            && self.permits_route_refinement()
            && label_width as f64 <= width.trunc()
            && label_height as f64 <= height.trunc()
            && self.label_position.is_none_or(|position| {
                if container {
                    matches!(position, 14 | 20)
                } else {
                    position == 17
                }
            })
    }
}

impl AuthoredObjectGeometry {
    pub(crate) fn prepare_layout_update(
        &self,
        node: crate::source_engine::SourceNodeGeometry,
    ) -> AuthoredObjectUpdate {
        let font = node.font_size.map(|size| {
            let value = size.to_string();
            let update = match &self.style.font_size {
                Some(existing) if !self.has_layout_font() || existing.value() == value => {
                    AuthoredFontUpdate::InPlace(value)
                }
                _ => AuthoredFontUpdate::Replacement(value.into()),
            };
            let mut size = i64::from(size);
            if self.has_class || self.sql_columns.is_some() {
                size += HEADER_FONT_ADD;
            }
            (size, update)
        });
        AuthoredObjectUpdate {
            top_left: [node.geometry.x, node.geometry.y],
            size: [node.geometry.width, node.geometry.height],
            label: node
                .caption
                .map(|label| (label.position, label.size.map(i64::from))),
            icon_position: node.icon_position,
            font,
        }
    }

    pub(crate) fn apply_layout_update(&mut self, update: AuthoredObjectUpdate) {
        self.top_left = Some(update.top_left);
        self.size = Some(update.size);
        if let Some((position, size)) = update.label {
            self.label_position = Some(position);
            self.label_size = size;
        }
        if let Some(position) = update.icon_position {
            self.icon_position = Some(position);
        }
        if let Some((size, update)) = update.font {
            match update {
                AuthoredFontUpdate::InPlace(value) => {
                    self.style
                        .font_size
                        .as_ref()
                        .expect("font scalar is unchanged before commit")
                        .edit(value);
                }
                AuthoredFontUpdate::Replacement(value) => self.style.font_size = Some(value),
            }
            self.text_font_size = size;
            self.mark_layout_font();
        }
    }

    pub(crate) fn authored_layout_state(&self) -> AuthoredObjectState {
        AuthoredObjectState {
            top_left: self.top_left,
            size: self.size,
            label_position: self.label_position,
            label_size: self.label_size,
            icon_position: self.icon_position,
            font_size: self.style.font_size.as_ref().map(AuthoredFontScalar::value),
            layout_font_size: self.has_layout_font(),
        }
    }

    pub(crate) fn font_scalar_identity(&self) -> Option<*const ()> {
        self.style
            .font_size
            .as_ref()
            .map(|font| Arc::as_ptr(&font.0).cast())
    }

    fn has_layout_font(&self) -> bool {
        let Some(current) = &self.style.font_size else {
            return false;
        };
        self.layout_font
            .as_ref()
            .map_or(self.serialized_layout_font, |assigned| {
                Arc::ptr_eq(&current.0, &assigned.scalar.0) && current.value() == assigned.value
            })
    }

    fn mark_layout_font(&mut self) {
        self.serialized_layout_font = false;
        self.layout_font = self.style.font_size.as_ref().map(|scalar| AssignedFont {
            scalar: scalar.clone(),
            value: scalar.value(),
        });
    }

    fn materialize_layout_font(&mut self) {
        if self.serialized_layout_font {
            self.mark_layout_font();
        }
    }

    pub(crate) fn replace_font(&mut self, value: i64) {
        self.materialize_layout_font();
        self.style.font_size = Some(value.to_string().into());
    }

    pub(crate) fn edit_font(&mut self, value: i64) -> Option<()> {
        self.materialize_layout_font();
        self.style.font_size.as_ref()?.edit(value.to_string());
        Some(())
    }

    pub(crate) fn share_font(&mut self, donor: &Self) -> Option<()> {
        self.materialize_layout_font();
        self.style.font_size = Some(donor.style.font_size.as_ref()?.clone());
        Some(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum AuthoredOpacity {
    Scalar(String),
    Number(f64),
    Normalized(StepOpacity),
}

impl AuthoredOpacity {
    fn value(&self) -> Option<String> {
        match self {
            Self::Scalar(value) => Some(value.clone()),
            _ => self.parsed().map(|value| value.to_string()),
        }
    }

    fn parsed(&self) -> Option<f64> {
        match self {
            Self::Scalar(value) => value.parse().ok(),
            Self::Number(value) | Self::Normalized(StepOpacity::Parsed(value)) => Some(*value),
            Self::Normalized(StepOpacity::Invalid) => None,
        }
    }
}

pub(super) fn paint_is_clear(value: Option<&str>) -> bool {
    paint::paint_alpha_bounds(value)[1] == 0
}

impl AuthoredStyle {
    pub(super) fn is_plain_except_font(&self) -> bool {
        self.opacity.is_none()
            && [
                &self.stroke,
                &self.fill,
                &self.fill_pattern,
                &self.stroke_width,
                &self.stroke_dash,
                &self.border_radius,
                &self.shadow,
                &self.three_dee,
                &self.multiple,
                &self.font,
                &self.font_color,
                &self.animated,
                &self.bold,
                &self.italic,
                &self.underline,
                &self.filled,
                &self.double_border,
                &self.text_transform,
            ]
            .into_iter()
            .all(Option::is_none)
    }

    pub(super) fn is_plain(&self) -> bool {
        self.font_size.is_none() && self.is_plain_except_font()
    }

    pub(super) fn step_opacity(&self) -> Option<StepOpacity> {
        self.opacity.as_ref().map(|opacity| {
            opacity
                .parsed()
                .map_or(StepOpacity::Invalid, StepOpacity::Parsed)
        })
    }

    pub(super) fn step_stroke_width(&self) -> Option<StepStrokeWidth> {
        Some(StepStrokeWidth {
            integer: self.stroke_width.as_deref()?.parse().ok()?,
            tween_offset: self.stroke_width_tween_offset,
        })
    }

    pub(super) fn board_hidden(&self) -> bool {
        self.opacity
            .as_ref()
            .is_some_and(|opacity| opacity.parsed().is_none_or(|value| value <= 0.0))
    }

    fn board_unpainted(&self, default_pattern: bool) -> bool {
        let pattern = self.fill_pattern.as_ref().map_or(default_pattern, |value| {
            !value.is_empty() && !value.eq_ignore_ascii_case("none")
        });
        !pattern
            && paint_is_clear(self.fill.as_deref())
            && (paint_is_clear(self.stroke.as_deref())
                || self
                    .step_stroke_width()
                    .is_some_and(|width| width.integer as f64 + width.tween_offset <= 0.0))
    }

    pub(super) fn stroke(&self) -> Option<&String> {
        self.stroke.as_ref()
    }

    pub(super) fn permits_edge_refinement(&self) -> bool {
        self.shadow.is_none()
            && self.border_radius.is_none()
            && self
                .stroke_width
                .as_deref()
                .is_none_or(|width| width == "2")
    }

    pub(super) fn to_source_edge_style(&self) -> SourceEdgeStyle {
        let scalar =
            |field: &Option<String>| field.clone().map(|value| SourceStyleScalar { value });
        SourceEdgeStyle {
            opacity: self
                .opacity
                .as_ref()
                .and_then(AuthoredOpacity::value)
                .map(|value| SourceStyleScalar { value }),
            stroke: scalar(&self.stroke),
            fill: scalar(&self.fill),
            fill_pattern: scalar(&self.fill_pattern),
            stroke_width: scalar(&self.stroke_width),
            stroke_dash: scalar(&self.stroke_dash),
            border_radius: scalar(&self.border_radius),
            shadow: scalar(&self.shadow),
            three_dee: scalar(&self.three_dee),
            multiple: scalar(&self.multiple),
            font: scalar(&self.font),
            font_size: self.font_size.as_ref().map(|value| SourceStyleScalar {
                value: value.value(),
            }),
            font_color: scalar(&self.font_color),
            animated: scalar(&self.animated),
            bold: scalar(&self.bold),
            italic: scalar(&self.italic),
            underline: scalar(&self.underline),
            filled: scalar(&self.filled),
            double_border: scalar(&self.double_border),
            text_transform: scalar(&self.text_transform),
        }
    }

    pub(super) fn border_radius(&self) -> Option<&str> {
        self.border_radius.as_deref()
    }

    pub(super) fn route_appearance(&self) -> Appearance {
        Appearance {
            opacity: self.opacity.as_ref().and_then(AuthoredOpacity::value),
            stroke: self.stroke.clone(),
            stroke_width: self.stroke_width.clone(),
            stroke_dash: self.stroke_dash.clone(),
            animated: self.animated.clone(),
        }
    }

    pub(super) fn filled(&self) -> Option<bool> {
        self.filled
            .as_deref()
            .map(|value| matches!(value, "1" | "t" | "T" | "TRUE" | "true" | "True"))
    }

    pub(super) fn has_zero_opacity(&self) -> bool {
        self.opacity.as_ref().and_then(AuthoredOpacity::parsed) == Some(0.0)
    }

    pub(super) fn has_transparent_stroke(&self) -> bool {
        self.stroke
            .as_deref()
            .is_some_and(|value| value.eq_ignore_ascii_case("transparent"))
    }

    pub(super) fn stroke_width(&self) -> Option<i32> {
        self.stroke_width
            .as_ref()
            .and_then(|value| value.parse().ok())
    }

    pub(super) fn validate(&self) -> Result<(), E> {
        if let Some(opacity) = &self.opacity
            && !opacity
                .parsed()
                .is_some_and(|value| (0.0..=1.0).contains(&value))
        {
            return Err(E::InvalidOpacity);
        }
        let font = self.font_size.as_ref().map(AuthoredFontScalar::value);
        for (raw, min, error) in [
            (self.stroke_width.as_deref(), 0, E::InvalidStrokeWidth),
            (font.as_deref(), 1, E::InvalidFontSize),
        ] {
            if raw.is_some_and(|raw| {
                raw.parse::<i64>().map_or(true, |value| {
                    !(min..=i64::from(MAX_COORDINATE)).contains(&value)
                })
            }) {
                return Err(error);
            }
        }
        for (raw, error) in [
            (self.animated.as_deref(), E::InvalidAnimated),
            (self.bold.as_deref(), E::InvalidBold),
            (self.double_border.as_deref(), E::InvalidDoubleBorder),
            (self.filled.as_deref(), E::InvalidFilled),
            (self.italic.as_deref(), E::InvalidItalic),
            (self.multiple.as_deref(), E::InvalidMultiple),
            (self.shadow.as_deref(), E::InvalidShadow),
            (self.three_dee.as_deref(), E::InvalidThreeDee),
            (self.underline.as_deref(), E::InvalidUnderline),
        ] {
            if raw.is_some_and(|value| !source_boolean(value)) {
                return Err(error);
            }
        }
        Ok(())
    }
}

fn source_boolean(value: &str) -> bool {
    matches!(
        value,
        "1" | "t" | "T" | "TRUE" | "true" | "True" | "0" | "f" | "F" | "FALSE" | "false" | "False"
    )
}

impl AuthoredObjectGeometry {
    pub(super) fn permits_route_refinement(&self) -> bool {
        let style = &self.style;
        !self.has_icon
            && !self.has_link
            && !self.has_tooltip
            && style.border_radius.is_none()
            && style.double_border.is_none()
            && style.stroke_width.is_none()
            && style.shadow.is_none()
            && style.three_dee.is_none()
            && style.multiple.is_none()
    }

    pub(super) fn validate_before_constraints(&self, require_position: bool) -> Result<(), E> {
        let [width, height] = self.size.ok_or(E::MissingBox)?;
        if require_position && self.top_left.is_none() {
            return Err(E::MissingPosition);
        }
        for (side, error) in [(width, E::WidthRange), (height, E::HeightRange)] {
            if side <= 0.0 || !valid_coordinate(side) {
                return Err(error);
            }
        }
        if let Some([x, y]) = self.top_left {
            for (coordinate, error) in [
                (x, E::TopLeftXRange),
                (y, E::TopLeftYRange),
                (x + width, E::BottomRightXRange),
                (y + height, E::BottomRightYRange),
            ] {
                if !valid_coordinate(coordinate) {
                    return Err(error);
                }
            }
        }
        validate_text_dimensions(self.label_size)?;
        self.style.validate()?;
        if self
            .label_position
            .is_some_and(|position| !(1..=33).contains(&position))
        {
            return Err(E::InvalidLabelPosition);
        }
        if self
            .icon_position
            .is_some_and(|position| !(1..=33).contains(&position))
        {
            return Err(E::InvalidIconPosition);
        }
        Ok(())
    }

    pub(super) fn validate_after_constraints(&self, columns: &mut usize) -> Result<i32, E> {
        let font_size = match &self.style.font_size {
            Some(font) => font.value().parse().map_err(|_| E::InvalidFontSize)?,
            None if self.has_class || self.sql_columns.is_some() => {
                self.text_font_size.wrapping_sub(HEADER_FONT_ADD)
            }
            None => self.text_font_size,
        };
        if !(1..=i64::from(MAX_COORDINATE)).contains(&font_size) {
            return Err(E::EffectiveFontSizeRange);
        }
        if let Some(count) = self.sql_columns {
            if !self.is_sql_table() {
                return Err(E::SqlPayloadOnNonTable);
            }
            if count > MAX_NODES - *columns {
                return Err(E::SqlColumnCount);
            }
            *columns += count;
        }
        i32::try_from(font_size).map_err(|_| E::EffectiveFontSizeRange)
    }

    fn is_sql_table(&self) -> bool {
        self.sql_shape
            || self
                .shape
                .as_deref()
                .is_some_and(|shape| shape.eq_ignore_ascii_case("sql_table"))
    }

    pub(super) fn install(&self, arena: &mut GraphArena, slot: usize, positioned: bool, font: i32) {
        let record = &mut arena.ordered_graph.nodes[slot];
        [record.width, record.height] = self.size.expect("object geometry was validated");
        // D2's HasLabel excludes body text from separate caption layout.
        if matches!(
            self.shape.as_deref(),
            Some("text" | "class" | "sql_table" | "code")
        ) {
            record.label = None;
        } else if let Some(label) = &mut record.label {
            [label.width, label.height] = self.label_size.map(|value| {
                f64::from(i32::try_from(value).expect("text dimensions were validated"))
            });
        }
        let label = record.label.as_ref().and(self.label_position);
        record.packing_decoration.is_3d = self.style.three_dee.as_deref() == Some("true");
        record.packing_decoration.is_multiple = self.style.multiple.as_deref() == Some("true");

        let state = &mut arena.node_state[slot];
        state.top_left = if positioned {
            self.top_left.map(|[x, y]| Point { x, y })
        } else {
            None
        };
        state.font_size =
            (self.style.font_size.is_none() || self.has_layout_font()).then_some(font);
        state.invisible = self
            .style
            .opacity
            .as_ref()
            .and_then(AuthoredOpacity::parsed)
            == Some(0.0);
        state.table_columns = self.sql_columns.unwrap_or_default();
        if self.is_sql_table() {
            state.source_shape = Some(D2ShapeKind::Table);
            state.source_shape_is_unset = false;
            record.shape = D2ShapeKind::Table.into();
        } else if let Some(raw) = &self.shape {
            let normalized = raw.to_lowercase();
            let kind = D2ShapeKind::from_dsl_name(&normalized);
            state.source_shape = kind;
            state.source_shape_is_unset = kind.is_none();
            state.force_hierarchy = normalized == "hierarchy";
            state.is_sequence_step = kind == Some(D2ShapeKind::Step);
            record.shape = kind.unwrap_or(D2ShapeKind::Square).into();
        }

        let icon = self
            .has_icon
            .then_some(self.icon_position.unwrap_or_default());
        arena.set_decoration_positions(slot, label, icon);
    }
}

pub(super) fn valid_coordinate(value: f64) -> bool {
    value.abs() <= f64::from(MAX_COORDINATE)
}

pub(super) fn validate_text_dimensions(dimensions: [i64; 2]) -> Result<(), E> {
    if dimensions.into_iter().any(|dimension| dimension < 0) {
        return Err(E::NegativeLabelSize);
    }
    if dimensions
        .into_iter()
        .any(|dimension| dimension > i64::from(MAX_COORDINATE))
    {
        return Err(E::LabelSizeRange);
    }
    Ok(())
}

/// Observation JSON can carry exact special values as IEEE-754 bit strings.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum Coordinate {
    Number(f64),
    Bits(#[serde(deserialize_with = "bits_value")] f64),
}

impl Coordinate {
    pub(super) fn value(&self) -> f64 {
        match self {
            Self::Number(value) | Self::Bits(value) => *value,
        }
    }
}

fn bits_value<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let bits = String::deserialize(deserializer)?;
    u64::from_str_radix(&bits, 16)
        .map(f64::from_bits)
        .map_err(de::Error::custom)
}

fn optional_pair<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<[f64; 2]>, D::Error> {
    Ok(Option::<[Coordinate; 2]>::deserialize(deserializer)?
        .map(|coordinates| coordinates.each_ref().map(Coordinate::value)))
}
