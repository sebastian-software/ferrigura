// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_validate.go.

use serde::{Deserialize, Deserializer, de};

use super::{AuthoredObjectError as E, MAX_COORDINATE};
use crate::ovg_seed::flat_search::Appearance;
use crate::{
    Point,
    layout_graph::{
        MAX_NODES,
        source_views::{GraphArena, StepOpacity},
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
    #[serde(default)]
    layout_font_size: bool,
    #[serde(default)]
    has_class: bool,
    #[serde(default)]
    sql_shape: bool,
    pub(super) sql_columns: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct AuthoredStyle {
    opacity: Option<StepOpacity>,
    stroke_width: Option<String>,
    border_radius: Option<String>,
    font_size: Option<String>,
    animated: Option<String>,
    bold: Option<String>,
    double_border: Option<String>,
    filled: Option<String>,
    italic: Option<String>,
    multiple: Option<String>,
    shadow: Option<String>,
    three_dee: Option<String>,
    underline: Option<String>,
}

impl AuthoredStyle {
    pub(super) fn permits_edge_refinement(&self) -> bool {
        self.shadow.is_none()
            && self.border_radius.is_none()
            && self
                .stroke_width
                .as_deref()
                .is_none_or(|width| width == "2")
    }

    pub(super) fn route_appearance(&self) -> Appearance {
        Appearance {
            stroke_width: self.stroke_width.clone(),
            animated: self.animated.clone(),
            ..Appearance::default()
        }
    }

    pub(super) fn filled(&self) -> Option<bool> {
        self.filled
            .as_deref()
            .map(|value| matches!(value, "1" | "t" | "T" | "TRUE" | "true" | "True"))
    }

    pub(super) fn stroke_width(&self) -> Option<i32> {
        self.stroke_width
            .as_ref()
            .and_then(|value| value.parse().ok())
    }

    pub(super) fn validate(&self) -> Result<(), E> {
        if let Some(opacity) = self.opacity
            && !matches!(opacity, StepOpacity::Parsed(v) if (0.0..=1.0).contains(&v))
        {
            return Err(E::InvalidOpacity);
        }
        for (raw, min, error) in [
            (self.stroke_width.as_deref(), 0, E::InvalidStrokeWidth),
            (self.font_size.as_deref(), 1, E::InvalidFontSize),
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
        let font_size = if self.has_class || self.sql_columns.is_some() {
            self.text_font_size.wrapping_sub(HEADER_FONT_ADD)
        } else {
            self.text_font_size
        };
        if !(1..=i64::from(MAX_COORDINATE)).contains(&font_size) {
            return Err(E::EffectiveFontSizeRange);
        }
        if let Some(count) = self.sql_columns {
            if !self.sql_shape {
                return Err(E::SqlPayloadOnNonTable);
            }
            if count > MAX_NODES - *columns {
                return Err(E::SqlColumnCount);
            }
            *columns += count;
        }
        i32::try_from(font_size).map_err(|_| E::EffectiveFontSizeRange)
    }

    pub(super) fn install(&self, arena: &mut GraphArena, slot: usize, positioned: bool, font: i32) {
        let record = &mut arena.ordered_graph.nodes[slot];
        [record.width, record.height] = self.size.expect("object geometry was validated");
        if let Some(label) = &mut record.label {
            [label.width, label.height] = self.label_size.map(|value| {
                f64::from(i32::try_from(value).expect("text dimensions were validated"))
            });
        }
        record.packing_decoration.is_3d = self.style.three_dee.as_deref() == Some("true");
        record.packing_decoration.is_multiple = self.style.multiple.as_deref() == Some("true");

        let state = &mut arena.node_state[slot];
        state.top_left = if positioned {
            self.top_left.map(|[x, y]| Point { x, y })
        } else {
            None
        };
        state.font_size = (self.style.font_size.is_none() || self.layout_font_size).then_some(font);
        state.invisible = matches!(self.style.opacity, Some(StepOpacity::Parsed(0.0)));
        state.table_columns = self.sql_columns.unwrap_or_default();
        if self.sql_shape {
            state.source_shape = Some(D2ShapeKind::Table);
        }

        let label = self.label_position;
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
