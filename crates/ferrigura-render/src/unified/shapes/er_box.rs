//! Entity cards in the default rendering: a tinted header and an open table of attribute names,
//! measured types, key badges, and comments. Empty columns take no room.

use std::fmt::Write as _;

use ferrigura_model::er::ErAttribute;
use ferrigura_syntax::class::parse_generic_types;
use ferrigura_text::{FontStyle, FontWeight};

use super::util::{self, attribute};
use super::{Intersect, ShapeInput, ShapeOutput};
use crate::RenderError;
use crate::common::decode_entities;
use crate::svg::{number, push_number};
use crate::unified::geom::BBox;
use crate::unified::label::{Anchor, LabelLayout, LabelSpec, layout_keeping_words, layout_type};

const RADIUS: f64 = 13.0;
const PADDING_X: f64 = 16.0;
const NAME_PADDING_Y: f64 = 12.0;
const ROW_PADDING_Y: f64 = 5.0;
const ROWS_PADDING_Y: f64 = 5.0;
const ROW_MIN_HEIGHT: f64 = 32.0;
const COLUMN_GAPS: [f64; 4] = [0.0, 18.0, 16.0, 12.0];
const BADGE_PAD_X: f64 = 4.0;
const BADGE_PAD_Y: f64 = 1.5;
const BADGE_GAP: f64 = 4.0;
const MIN_WIDTH: f64 = 150.0;

const TEXT_COLUMNS: [(usize, &str); 3] = [
    (0, "attribute-name"),
    (1, "attribute-type"),
    (3, "attribute-comment"),
];

enum Column {
    Name,
    Type,
    Field,
}

/// Measures the same plain text the card draws, including literal angle brackets in ER types,
/// wrapped between words at `width`.
fn line(
    input: &ShapeInput<'_>,
    styles: &[String],
    text: &str,
    size: f64,
    column: Column,
    width: f64,
) -> Result<LabelLayout, RenderError> {
    let decoded = decode_entities(text)
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let spec = LabelSpec {
        fonts: input.config.fonts.clone(),
        text: &decoded,
        // Mermaid 13 reads every cell of an attribute as the entity's label is read.
        label_type: input.node.label_reading(),
        width,
        is_node: true,
        anchor: Anchor::Start,
        wrap_in_style: true,
        add_background: false,
        styles,
        font_size: size,
        title: false,
    };
    match column {
        Column::Name => crate::unified::label::layout_with(
            &spec,
            Some(FontWeight::Number(600)),
            FontStyle::Normal,
            true,
        ),
        Column::Type => layout_type(&spec, FontStyle::Normal),
        Column::Field => layout_keeping_words(&spec),
    }
}

fn baseline(label: &LabelLayout) -> f64 {
    label.lines.first().map_or(0.0, |line| line.baseline)
}

/// Writes a text group with its bounding box's left edge at `x` and first baseline at `y`.
fn push_text_group(
    out: &mut String,
    class: &str,
    (x, y): (f64, f64),
    label: &LabelLayout,
    style: &str,
) {
    out.push_str("<g class=\"label ");
    out.push_str(class);
    out.push_str("\" transform=\"translate(");
    push_number(out, x - label.bbox.x);
    out.push_str(", ");
    push_number(out, y - baseline(label));
    out.push_str(")\">");
    let mut text_style = String::with_capacity(20 + style.len());
    text_style.push_str("font-size:");
    push_number(&mut text_style, label.font_size);
    text_style.push_str("px;");
    text_style.push_str(style);
    label.write_svg_into(out, &text_style);
    out.push_str("</g>");
}

struct Badge {
    label: LabelLayout,
    kind: &'static str,
}

impl Badge {
    fn width(&self) -> f64 {
        self.label.bbox.width + 2.0 * BADGE_PAD_X
    }

    fn push_svg(&self, out: &mut String, x: f64, y: f64, style: &str) {
        let label = &self.label;
        let top = y + label.bbox.y - baseline(label) - BADGE_PAD_Y;
        out.push_str("<g class=\"key-badge key-");
        out.push_str(self.kind);
        out.push_str("\"><rect x=\"");
        push_number(out, x);
        out.push_str("\" y=\"");
        push_number(out, top);
        out.push_str("\" width=\"");
        push_number(out, self.width());
        out.push_str("\" height=\"");
        push_number(out, label.bbox.height + 2.0 * BADGE_PAD_Y);
        out.push_str("\" rx=\"4\"/>");
        push_text_group(out, "key-text", (x + BADGE_PAD_X, y), label, style);
        out.push_str("</g>");
    }
}

struct Row {
    labels: [Option<LabelLayout>; 3],
    badges: Vec<Badge>,
    ascent: f64,
    descent: f64,
    badge_width: f64,
}

impl Row {
    fn measure(
        input: &ShapeInput<'_>,
        styles: &[String],
        attribute: &ErAttribute,
        size: f64,
    ) -> Result<Self, RenderError> {
        let cell = |text: &str, size, is_type| {
            if text.is_empty() {
                Ok(None)
            } else {
                line(
                    input,
                    styles,
                    text,
                    size,
                    if is_type { Column::Type } else { Column::Field },
                    f64::INFINITY,
                )
                .map(Some)
            }
        };
        let detail = size * super::CARD_DETAIL_SCALE;
        let labels = [
            cell(&attribute.name, size, false)?,
            cell(&parse_generic_types(&attribute.attr_type), detail, true)?,
            cell(&attribute.comment, detail, false)?,
        ];
        let badges = attribute
            .keys
            .iter()
            .map(|key| {
                let kind = match key.as_str() {
                    "PK" => "pk",
                    "FK" => "fk",
                    "UK" => "uk",
                    _ => "other",
                };
                let label = line(
                    input,
                    styles,
                    key,
                    size * 0.75,
                    Column::Field,
                    f64::INFINITY,
                )?;
                Ok(Badge { label, kind })
            })
            .collect::<Result<Vec<_>, RenderError>>()?;
        let (mut ascent, mut descent) = (0.0_f64, 0.0_f64);
        for (label, padding) in labels
            .iter()
            .flatten()
            .map(|label| (label, 0.0))
            .chain(badges.iter().map(|badge| (&badge.label, BADGE_PAD_Y)))
        {
            ascent = ascent.max(baseline(label) - label.bbox.y + padding);
            descent = descent.max(label.bbox.bottom() - baseline(label) + padding);
        }
        let badge_width = badges.iter().map(Badge::width).sum::<f64>()
            + BADGE_GAP * badges.len().saturating_sub(1) as f64;
        Ok(Self {
            labels,
            badges,
            ascent,
            descent,
            badge_width,
        })
    }

    fn height(&self) -> f64 {
        (self.ascent + self.descent + 2.0 * ROW_PADDING_Y).max(ROW_MIN_HEIGHT)
    }
}

/// Draws a card around the origin, honoring the node size if the layout has grown the card.
pub(super) fn er_box(input: &ShapeInput<'_>) -> Result<ShapeOutput, RenderError> {
    let node = input.node;
    let fields = node.entity.as_ref();
    let label = fields
        .map(|fields| fields.alias.as_str())
        .filter(|alias| !alias.is_empty())
        .unwrap_or(&node.label);
    let styles = util::styles2string(node);
    let text_style = util::node_text_style(&styles.label);
    let declarations: Vec<String> = styles
        .label
        .split(';')
        .filter(|declaration| !declaration.is_empty())
        .map(str::to_owned)
        .collect();
    let font_size = input.config.globals.row_size(input.config.theme);
    // The name of an entity with no attributes wraps at `er.wrappingWidth` (Mermaid 13, D751);
    // the name of a table stays on one line.
    let bare = fields.is_none_or(|fields| fields.attributes.is_empty());
    let name_width = if bare {
        input.config.section.er.wrapping_width
    } else {
        f64::INFINITY
    };
    let name = line(
        input,
        &declarations,
        label,
        font_size * super::CARD_NAME_SCALE,
        Column::Name,
        name_width,
    )?;
    let rows = fields
        .into_iter()
        .flat_map(|fields| &fields.attributes)
        .map(|entry| Row::measure(input, &declarations, entry, font_size))
        .collect::<Result<Vec<_>, _>>()?;

    let mut widths = [0.0_f64; 4];
    for row in &rows {
        for ((column, _), label) in TEXT_COLUMNS.into_iter().zip(&row.labels) {
            if let Some(label) = label {
                widths[column] = widths[column].max(label.bbox.width);
            }
        }
        widths[2] = widths[2].max(row.badge_width);
    }
    let mut starts = [0.0; 4];
    let mut rows_width = 0.0;
    for (column, width) in widths.into_iter().enumerate() {
        if width > 0.0 {
            if rows_width > 0.0 {
                rows_width += COLUMN_GAPS[column];
            }
            starts[column] = rows_width;
            rows_width += width;
        }
    }

    let width = (rows_width.max(name.bbox.width) + 2.0 * PADDING_X)
        .max(MIN_WIDTH)
        .max(node.width.unwrap_or(0.0));
    // Keep trailing badges against the right padding when the card's minimum or title widens it.
    if widths[2] > 0.0 {
        let slack = width - 2.0 * PADDING_X - rows_width;
        starts[2] += slack;
        starts[3] += slack;
    }
    let head_height = name.bbox.height + 2.0 * NAME_PADDING_Y;
    let rows_height = if rows.is_empty() {
        0.0
    } else {
        rows.iter().map(Row::height).sum::<f64>() + 2.0 * ROWS_PADDING_Y
    };
    let height = (head_height + rows_height)
        .max(node.height.unwrap_or(0.0))
        .max(node.size_floor.unwrap_or_default().1);
    let left = -width / 2.0;
    let top = -height / 2.0;
    let text_left = left + PADDING_X;
    let empty_class = if rows.is_empty() { " entity-empty" } else { "" };
    let mut svg = format!(
        "<g class=\"basic label-container outer-path entity-card{empty_class}\"><rect class=\"outline\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{RADIUS}\"{}/></g>",
        number(left),
        number(top),
        number(width),
        number(height),
        attribute("style", &styles.node),
    );
    if !rows.is_empty() {
        // Leave the outline visible around the inset header fill.
        let inset = 0.625;
        let header = util::header_path(width - 2.0 * inset, head_height - inset, RADIUS - inset);
        let header_style = styles
            .entries
            .iter()
            .find(|(key, _)| key == "fill")
            .map_or_else(String::new, |(_, color)| {
                attribute("style", &format!("--entityHeaderBase:{color}"))
            });
        let divider_y = number(top + head_height);
        let _ = write!(
            svg,
            "<path class=\"entity-header\" d=\"{header}\" transform=\"translate({} {})\"{header_style}/><line class=\"divider\" x1=\"{}\" x2=\"{}\" y1=\"{divider_y}\" y2=\"{divider_y}\"/>",
            number(left + inset),
            number(top + inset),
            number(left),
            number(left + width),
        );
    }
    let name_y = if rows.is_empty() {
        -name.bbox.height / 2.0
    } else {
        top + NAME_PADDING_Y
    };
    push_text_group(
        &mut svg,
        "name",
        (text_left, name_y + baseline(&name) - name.bbox.y),
        &name,
        &text_style,
    );

    if !rows.is_empty() {
        svg.push_str("<g class=\"attributes\">");
        let mut y = top + head_height + ROWS_PADDING_Y;
        for row in &rows {
            let row_baseline = y + (row.height() + row.ascent - row.descent) / 2.0;
            for ((column, class), label) in TEXT_COLUMNS.into_iter().zip(&row.labels) {
                if let Some(label) = label {
                    push_text_group(
                        &mut svg,
                        class,
                        (text_left + starts[column], row_baseline),
                        label,
                        &text_style,
                    );
                }
            }
            if !row.badges.is_empty() {
                svg.push_str("<g class=\"attribute-keys\">");
                let mut x = text_left + starts[2] + widths[2] - row.badge_width;
                for badge in &row.badges {
                    badge.push_svg(&mut svg, x, row_baseline, &text_style);
                    x += badge.width() + BADGE_GAP;
                }
                svg.push_str("</g>");
            }
            y += row.height();
        }
        svg.push_str("</g>");
    }

    let bbox = BBox::new(left, top, width, height);
    let texts = std::iter::once(name)
        .chain(rows.into_iter().flat_map(|row| {
            row.labels
                .into_iter()
                .flatten()
                .chain(row.badges.into_iter().map(|badge| badge.label))
        }))
        .collect();
    Ok(ShapeOutput {
        svg,
        after_label: String::new(),
        label_offset: None,
        label: None,
        texts,
        group_attributes: String::new(),
        element: bbox,
        bbox,
        intersect: Intersect::Rect,
    })
}
