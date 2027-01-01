//! The boxes with their texts set: how large each one is, and where its rows are.

use crate::RenderError;

use super::boxes::{JsonBox, Kind, Row};
use super::style::{Classes, Look};
use super::text::{Setter, Setting, Text};

/// The room beside the texts of a box.
pub(super) const PADDING_X: f64 = 16.0;
/// The room above and below a header's text.
const TITLE_PADDING_Y: f64 = 12.0;
/// The least height of a row.
const ROW_HEIGHT: f64 = 32.0;
/// The room above and below the texts of a row.
const ROW_PADDING_Y: f64 = 5.0;
/// The room above the first row and below the last one.
const ROWS_PADDING_Y: f64 = 5.0;
/// The room between the keys and the values.
const COLUMN_GAP: f64 = 18.0;
/// The room between a header and what a folded box holds.
const FOLDED_GAP: f64 = 10.0;
/// The size of a color swatch.
pub(super) const SWATCH: f64 = 12.0;
/// The room between a swatch and its value.
pub(super) const SWATCH_GAP: f64 = 7.0;
/// The least width of a box.
const MIN_WIDTH: f64 = 64.0;

/// A box with its texts set. Every place in it is from its upper left corner.
pub(super) struct Card<'a> {
    /// What the box draws.
    pub of: &'a JsonBox<'a>,
    /// What the classes and styles of its value change.
    pub look: Look<'a>,
    /// The header.
    pub title: Option<Text>,
    /// What a folded box holds, and where this text starts.
    pub folded: Option<(Text, f64)>,
    /// The height of the header, 0 without one.
    pub title_height: f64,
    /// The rows.
    pub rows: Vec<CardRow<'a>>,
    /// Where the values start.
    pub value_x: f64,
    /// The width of the box.
    pub width: f64,
    /// The height of the box.
    pub height: f64,
}

/// A row with its texts set.
pub(super) struct CardRow<'a> {
    /// What the row draws.
    pub of: &'a Row<'a>,
    /// What the classes and styles of its value change, when the row shows them.
    pub look: Look<'a>,
    /// The key or the index.
    pub key: Option<Text>,
    /// The value.
    pub value: Text,
    /// The color of the swatch before the value.
    pub swatch: Option<&'a str>,
    /// Where the row starts.
    pub y: f64,
    /// The height of the row.
    pub height: f64,
}

impl CardRow<'_> {
    /// Where the first line of a text of the row starts.
    pub fn text_y(&self) -> f64 {
        let texts = self
            .key
            .iter()
            .chain([&self.value])
            .map(Text::height)
            .fold(0.0, f64::max);
        self.y + (self.height - texts) / 2.0
    }

    /// The middle of the row, where its line leaves.
    pub fn middle(&self) -> f64 {
        self.y + self.height / 2.0
    }
}

impl Card<'_> {
    /// Where the line of an alias enters the box at its side: in the header, or under the first row,
    /// where no line leaves.
    pub fn reference(&self) -> f64 {
        match self.rows.first() {
            Some(row) if self.title.is_none() => row.y + row.height,
            _ => self.title_height / 2.0,
        }
    }

    /// Where a line enters the header at its side.
    pub fn title_middle(&self) -> f64 {
        if self.title.is_some() {
            self.title_height / 2.0
        } else {
            self.height / 2.0
        }
    }
}

/// Sets the texts of a box at the font size `size`.
pub(super) fn set<'a>(
    of: &'a JsonBox<'a>,
    classes: &Classes<'a>,
    size: f64,
    setter: &mut Setter,
) -> Result<Card<'a>, RenderError> {
    let look = classes.look(of.value, true);
    let plain = Setting {
        weight: 400,
        italic: false,
        size,
    };
    let title = of
        .header
        .as_deref()
        .map(|header| {
            setter.set(
                header,
                look.setting(Setting {
                    weight: 600,
                    ..plain
                }),
            )
        })
        .transpose()?;
    let (mut title_width, mut title_texts) = title
        .as_ref()
        .map_or((0.0, 0.0), |title| (title.width(), title.height()));
    let folded = match &of.folded {
        None => None,
        Some(holds) => {
            let text = setter.set(holds, look.setting(plain))?;
            let x = PADDING_X + title_width + FOLDED_GAP;
            title_width += FOLDED_GAP + text.width();
            title_texts = title_texts.max(text.height());
            Some((text, x))
        }
    };
    let title_height = if title.is_some() {
        title_texts + 2.0 * TITLE_PADDING_Y
    } else {
        0.0
    };

    let mut rows = Vec::with_capacity(of.rows.len());
    let (mut key_width, mut value_width) = (0.0_f64, 0.0_f64);
    let mut y = title_height + ROWS_PADDING_Y;
    for row in &of.rows {
        let row_look = if row.is_styled() {
            classes.look(row.value, false)
        } else {
            Look::default()
        };
        let setting = row_look.setting(look.setting(plain));
        let key = row
            .key
            .as_deref()
            .map(|key| setter.set(key, setting))
            .transpose()?;
        let value_setting = row_look.setting(look.setting(Setting {
            italic: row.kind == Kind::Null,
            ..plain
        }));
        let value = setter.set(&row.text, value_setting)?;
        let swatch = row.swatch.filter(|text| is_hex_color(text));
        key_width = key.as_ref().map_or(0.0, Text::width).max(key_width);
        let swatch_width = swatch.map_or(0.0, |_| SWATCH + SWATCH_GAP);
        value_width = value_width.max(value.width() + swatch_width);
        let texts = key.as_ref().map_or(0.0, Text::height).max(value.height());
        let height = ROW_HEIGHT.max(texts + 2.0 * ROW_PADDING_Y);
        rows.push(CardRow {
            of: row,
            look: row_look,
            key,
            value,
            swatch,
            y,
            height,
        });
        y += height;
    }
    let has_keys = rows.iter().any(|row| row.key.is_some());
    let value_x = if has_keys {
        (PADDING_X + key_width + COLUMN_GAP).ceil()
    } else {
        PADDING_X
    };
    let width = if rows.is_empty() {
        0.0
    } else {
        value_x + value_width + PADDING_X
    };
    Ok(Card {
        of,
        look,
        title,
        folded,
        title_height,
        value_x,
        width: width
            .max(title_width + 2.0 * PADDING_X)
            .max(MIN_WIDTH)
            .ceil(),
        height: if rows.is_empty() {
            title_height
        } else {
            y + ROWS_PADDING_Y
        },
        rows,
    })
}

/// Whether a text is a color as `#rgb` or `#rrggbb`.
fn is_hex_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 3 | 6) && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}
