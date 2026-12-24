//! Default class cards with a tinted header and separate attribute and method compartments.
//! Member names and visibility marks use the diagram font. Types share a right-aligned column
//! in a smaller face. Rows are plain text so generic types and names like `__init__` stay literal.

use ferrigura_model::class::{ClassMember, MemberType};
use ferrigura_model::flowchart::LabelType;
use ferrigura_syntax::class::parse_generic_types;
use ferrigura_text::{FontStyle, FontWeight};

use super::util::{self, Part};
use super::{Intersect, ShapeInput};
use crate::RenderError;
use crate::common::decode_entities;
use crate::style::Role;
use crate::svg::{number, push_number};
use crate::unified::data::ClassNodeData;
use crate::unified::geom::BBox;
use crate::unified::label::{Anchor, LabelLayout, LabelSpec, layout_in_style, layout_type};

/// The room at the left and the right of the rows.
const PADDING_X: f64 = 16.0;

/// The room above and below the annotation and the name.
const NAME_PADDING_Y: f64 = 12.0;

/// The room above the first row of a member compartment.
const MEMBERS_PADDING_TOP: f64 = 11.0;

/// The room below the last row of a member compartment.
const MEMBERS_PADDING_BOTTOM: f64 = 12.0;

/// The gap between two member rows.
const ROW_GAP: f64 = 8.0;

/// The gap between the annotation and the name.
const ANNOTATION_GAP: f64 = 3.0;

/// The size of the type column, relative to the member name.
const TYPE_SCALE: f64 = 0.8;

/// The space between the widest name and the widest type.
const TYPE_GAP: f64 = 18.0;

/// The width at which cards with typed rows have room for both columns.
const MIN_TYPED_WIDTH: f64 = 216.0;

/// The radius of the card corners.
const CARD_RADIUS: f64 = 13.0;

/// The half-width of the outline. The header starts just inside the stroke.
const HEADER_INSET: f64 = 0.625;

/// The size of the annotation, relative to the diagram's font size.
const ANNOTATION_SCALE: f64 = 0.875;

/// The width of the column of the visibility marks, relative to the member size: the names of the
/// members start on one line whatever their mark.
const MARK_COLUMN: f64 = 1.25;

/// The narrowest box: a class with a short name still reads as a box, not as a tag.
pub const MIN_WIDTH: f64 = 120.0;

/// The role of a class in the default rendering, from its first annotation: an interface or an
/// abstract class, which is not instantiated, and an enumeration, a fixed set of values. Other
/// annotations, such as `<<service>>`, carry none.
#[must_use]
pub fn role(class: &ClassNodeData) -> Option<Role> {
    let annotation = class.annotations.first()?.trim().to_ascii_lowercase();
    match annotation.as_str() {
        "interface" | "abstract" => Some(Role::Interface),
        "enumeration" | "enum" => Some(Role::Enumeration),
        _ => None,
    }
}

/// A laid-out member, with its optional cells on a shared baseline.
struct Row {
    mark: Option<LabelLayout>,
    public: bool,
    name: LabelLayout,
    data_type: Option<LabelLayout>,
    style: &'static str,
}

impl Row {
    fn labels(&self) -> impl Iterator<Item = &LabelLayout> {
        self.mark.iter().chain([&self.name]).chain(&self.data_type)
    }
}

/// The common layout for the plain-text cells.
fn line_spec<'a>(
    input: &ShapeInput<'_>,
    text: &'a str,
    size: f64,
    anchor: Anchor,
) -> LabelSpec<'a> {
    LabelSpec {
        fonts: input.config.fonts.clone(),
        text,
        label_type: LabelType::Text,
        width: f64::INFINITY,
        is_node: true,
        anchor,
        wrap_in_style: true,
        add_background: false,
        styles: &[],
        font_size: size,
        title: false,
    }
}

/// Lays out a line in the diagram's font.
fn line(
    input: &ShapeInput<'_>,
    text: &str,
    size: f64,
    anchor: Anchor,
    weight: Option<FontWeight>,
    style: FontStyle,
) -> Result<LabelLayout, RenderError> {
    let literal = text.replace('<', "&lt;").replace('>', "&gt;");
    layout_in_style(&line_spec(input, &literal, size, anchor), weight, style)
}

/// The rows of a member compartment. `marks` keeps the visibility marks of the class.
fn rows<'a>(
    input: &ShapeInput<'_>,
    members: &'a [ClassMember],
    size: f64,
    marks: &mut Vec<(&'a str, LabelLayout)>,
) -> Result<Vec<Row>, RenderError> {
    members
        .iter()
        .map(|member| {
            let mark = member.visibility.as_str();
            let mark_layout = match mark {
                "+" | "-" | "#" | "~" => {
                    let index = match marks.iter().position(|(known, _)| *known == mark) {
                        Some(index) => index,
                        None => {
                            let text = if mark == "-" { "−" } else { mark };
                            let label =
                                line(input, text, size, Anchor::Start, None, FontStyle::Normal)?;
                            marks.push((mark, label));
                            marks.len() - 1
                        }
                    };
                    Some(marks[index].1.clone())
                }
                _ => None,
            };
            let (name, data_type) = member_columns(member);
            let (style, text_style) = match member.classifier.as_str() {
                "*" => (FontStyle::Italic, ""),
                "$" => (FontStyle::Normal, "text-decoration:underline"),
                _ => (FontStyle::Normal, ""),
            };
            Ok(Row {
                mark: mark_layout,
                public: mark == "+",
                name: line(input, &name, size, Anchor::Start, None, style)?,
                data_type: data_type
                    .map(|value| {
                        let value = value.replace('<', "&lt;").replace('>', "&gt;");
                        layout_type(
                            &line_spec(input, &value, size * TYPE_SCALE, Anchor::Start),
                            style,
                        )
                    })
                    .transpose()?,
                style: text_style,
            })
        })
        .collect()
}

fn member_columns(member: &ClassMember) -> (String, Option<String>) {
    let name = parse_generic_types(member.id.trim());
    if member.member_type == MemberType::Method {
        let parameters = parse_generic_types(member.parameters.as_deref().unwrap_or("").trim());
        let return_type = member
            .return_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| {
                let value = value
                    .strip_prefix(':')
                    .filter(|value| value.starts_with(char::is_whitespace))
                    .map_or(value, str::trim_start);
                parse_generic_types(value)
            })
            .filter(|value| !value.is_empty());
        return (format!("{name}({parameters})"), return_type);
    }
    let decoded = decode_entities(&name);
    match attribute_columns(&decoded) {
        Some((name, data_type)) => (name.to_owned(), Some(data_type.to_owned())),
        None => (name, None),
    }
}

/// A typed attribute has a type followed by a single name. Whitespace within generic parameters
/// belongs to the type, and other whitespace or punctuation leaves a free-form row intact.
fn attribute_columns(text: &str) -> Option<(&str, &str)> {
    let (data_type, name) = text.rsplit_once(char::is_whitespace)?;
    let data_type = data_type.trim_end();
    if data_type.ends_with([':', '.']) {
        return None;
    }
    let mut name_chars = name.chars();
    if !name_chars
        .next()
        .is_some_and(|c| c == '_' || c.is_alphabetic())
        || !name_chars.all(|c| c == '_' || c.is_alphanumeric())
        || !data_type
            .chars()
            .next()
            .is_some_and(|c| c == '_' || c.is_alphabetic())
    {
        return None;
    }
    let mut delimiters = Vec::new();
    for c in data_type.chars() {
        match c {
            '<' => delimiters.push('>'),
            '[' => delimiters.push(']'),
            '>' | ']' if delimiters.pop() != Some(c) => return None,
            '>' | ']' | '_' | '.' | ':' | '?' => {}
            ',' | '&' if !delimiters.is_empty() => {}
            c if c.is_alphanumeric() || (c.is_whitespace() && !delimiters.is_empty()) => {}
            _ => return None,
        }
    }
    delimiters.is_empty().then_some((name, data_type))
}

/// Writes a text group at `(x, y)`: its class, the text's own style, and the label. The text
/// carries the size it was laid out at, which the style sheet's size of the diagram would not give
/// it.
fn push_text_group(
    out: &mut String,
    class: &str,
    (x, y): (f64, f64),
    label: &LabelLayout,
    style: &str,
    fill: &str,
) {
    out.push_str("<g class=\"");
    out.push_str(class);
    out.push_str("\" transform=\"translate(");
    push_number(out, x);
    out.push_str(", ");
    push_number(out, y);
    out.push_str(")\">");
    let mut text_style = String::with_capacity(48);
    text_style.push_str("font-size:");
    push_number(&mut text_style, label.font_size);
    text_style.push_str("px;");
    text_style.push_str(style);
    text_style.push(';');
    text_style.push_str(fill);
    label.write_svg_into(out, &text_style);
    out.push_str("</g>");
}

fn first_baseline(label: &LabelLayout) -> f64 {
    label.lines.first().map_or(0.0, |line| line.baseline)
}

/// The height of the compartment and the row baselines relative to its top.
fn compartment(rows: &[Row]) -> (f64, Vec<f64>) {
    let mut tops = Vec::with_capacity(rows.len());
    if rows.is_empty() {
        return (0.0, tops);
    }
    let mut y = MEMBERS_PADDING_TOP;
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            y += ROW_GAP;
        }
        let top = row
            .labels()
            .map(|label| label.bbox.y - first_baseline(label))
            .fold(0.0, f64::min);
        let bottom = row
            .labels()
            .map(|label| label.bbox.bottom() - first_baseline(label))
            .fold(0.0, f64::max);
        tops.push(y - top);
        y += bottom - top;
    }
    (y + MEMBERS_PADDING_BOTTOM, tops)
}

/// What the default rendering's class box draws: its part, and the texts of its rows.
pub(super) struct ClassBoxOutput {
    /// The part, with the outline as its box.
    pub part: Part,
    /// The laid-out texts, whose fonts the diagram embeds.
    pub texts: Vec<LabelLayout>,
}

/// Draws the default rendering's class box around the origin.
pub(super) fn class_box(input: &ShapeInput<'_>) -> Result<ClassBoxOutput, RenderError> {
    let empty = ClassNodeData::default();
    let data = input.node.class.as_ref().unwrap_or(&empty);
    let font_size =
        util::theme_number(&input.config.theme.font_size).unwrap_or(input.config.globals.font_size);
    let annotation_size = font_size * ANNOTATION_SCALE;
    let raw_styles = data.styles.join(";");
    let styles = crate::common::resolve_entity_placeholders(&raw_styles);
    let style = if styles.is_empty() {
        String::new()
    } else {
        util::attribute("style", &styles)
    };

    let annotation = data
        .annotations
        .first()
        .map(|first| {
            line(
                input,
                &format!("«{first}»"),
                annotation_size,
                Anchor::Middle,
                None,
                FontStyle::Normal,
            )
        })
        .transpose()?;
    let name = line(
        input,
        &data.text,
        font_size,
        Anchor::Middle,
        Some(FontWeight::Bold),
        FontStyle::Normal,
    )?;
    let mut marks = Vec::new();
    let members = rows(input, &data.members, font_size, &mut marks)?;
    let methods = rows(input, &data.methods, font_size, &mut marks)?;

    let all_rows = || members.iter().chain(&methods);
    let mark_width = all_rows()
        .filter_map(|row| row.mark.as_ref())
        .map(|mark| (mark.bbox.right() + font_size * 0.25).max(font_size * MARK_COLUMN))
        .fold(0.0, f64::max);
    let name_width = all_rows()
        .map(|row| row.name.bbox.right())
        .fold(0.0, f64::max);
    let type_width = all_rows()
        .filter_map(|row| row.data_type.as_ref())
        .map(|label| label.bbox.width)
        .fold(0.0, f64::max);
    let (type_gap, minimum) = if type_width > 0.0 {
        (TYPE_GAP, MIN_TYPED_WIDTH)
    } else {
        (0.0, MIN_WIDTH)
    };
    let row_width = mark_width + name_width + type_gap + type_width;
    let head_width = name
        .bbox
        .width
        .max(annotation.as_ref().map_or(0.0, |label| label.bbox.width));
    let width = (row_width.max(head_width) + 2.0 * PADDING_X)
        .max(minimum)
        .max(input.node.width.unwrap_or(0.0));

    let annotation_height = annotation
        .as_ref()
        .map_or(0.0, |label| label.bbox.height + ANNOTATION_GAP);
    let head_height = NAME_PADDING_Y * 2.0 + annotation_height + name.bbox.height;
    let (members_height, member_tops) = compartment(&members);
    let (methods_height, method_tops) = compartment(&methods);
    // A box grown along its height keeps its compartments at the top.
    let height =
        (head_height + members_height + methods_height).max(input.node.height.unwrap_or(0.0));
    let has_rows = !members.is_empty() || !methods.is_empty();
    let header_height = if has_rows { head_height } else { height };
    let x = -width / 2.0;
    let y = -height / 2.0;

    let mut svg = format!(
        "<g class=\"basic label-container class-card\"><rect class=\"outline\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{radius}\" ry=\"{radius}\"{}/>",
        number(x),
        number(y),
        number(width),
        number(height),
        style,
        radius = number(CARD_RADIUS),
    );
    // The panel sits inside the outline, leaving its stroke visible along the rounded corners.
    let inset = HEADER_INSET;
    let header_style = styles
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .rfind(|(property, _)| property.trim().eq_ignore_ascii_case("fill"))
        .map_or_else(String::new, |(_, value)| {
            util::attribute("style", &format!("fill:{value}"))
        });
    let header = if has_rows {
        format!(
            "<path class=\"class-header\" transform=\"translate({}, {})\" d=\"{}\"{}/>",
            number(x + inset),
            number(y + inset),
            util::header_path(
                width - inset * 2.0,
                header_height - inset,
                CARD_RADIUS - inset
            ),
            header_style,
        )
    } else {
        format!(
            "<rect class=\"class-header\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\"{}/>",
            number(x + inset),
            number(y + inset),
            number(width - 2.0 * inset),
            number(height - 2.0 * inset),
            number(CARD_RADIUS - inset),
            header_style,
        )
    };
    svg.push_str(&header);
    svg.push_str("</g>");
    let fill = tspan_style(&styles).unwrap_or_default();

    let mut top = y + NAME_PADDING_Y + (header_height - head_height) / 2.0;
    if let Some(annotation) = &annotation {
        push_text_group(
            &mut svg,
            "annotation-group text",
            (0.0, top - annotation.bbox.y),
            annotation,
            "",
            &fill,
        );
        top += annotation.bbox.height + ANNOTATION_GAP;
    }
    push_text_group(
        &mut svg,
        "label-group text",
        (0.0, top - name.bbox.y),
        &name,
        "",
        &fill,
    );

    let mut dividers = String::new();
    let mut divider_y = y + head_height;
    for (class, rows, tops, compartment_height) in [
        ("members-group text", &members, &member_tops, members_height),
        ("methods-group text", &methods, &method_tops, methods_height),
    ] {
        if rows.is_empty() {
            continue;
        }
        let inset = if divider_y == y + head_height {
            0.0
        } else {
            PADDING_X
        };
        dividers.push_str(&format!(
            "<line class=\"divider\" x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"{}/>",
            number(x + inset),
            number(x + width - inset),
            style,
            y = number(divider_y),
        ));
        svg.push_str("<g class=\"");
        svg.push_str(class);
        svg.push_str("\">");
        for (row, &row_top) in rows.iter().zip(tops) {
            let row_y = divider_y + row_top;
            if let Some(mark) = &row.mark {
                let class = if row.public {
                    "visibility public"
                } else {
                    "visibility"
                };
                push_text_group(
                    &mut svg,
                    class,
                    (x + PADDING_X, row_y - first_baseline(mark)),
                    mark,
                    "",
                    &fill,
                );
            }
            push_text_group(
                &mut svg,
                "label",
                (
                    x + PADDING_X + mark_width,
                    row_y - first_baseline(&row.name),
                ),
                &row.name,
                row.style,
                &fill,
            );
            if let Some(data_type) = &row.data_type {
                push_text_group(
                    &mut svg,
                    "member-type",
                    (
                        x + width - PADDING_X - data_type.bbox.right(),
                        row_y - first_baseline(data_type),
                    ),
                    data_type,
                    row.style,
                    &fill,
                );
            }
        }
        svg.push_str("</g>");
        divider_y += compartment_height;
    }
    svg.push_str(&dividers);

    let bbox = BBox::new(x, y, width, height);
    let texts = annotation
        .into_iter()
        .chain(std::iter::once(name))
        .chain(
            members
                .into_iter()
                .chain(methods)
                .flat_map(|row| row.mark.into_iter().chain([row.name]).chain(row.data_type)),
        )
        .collect();
    Ok(ClassBoxOutput {
        part: Part::without_label(svg, bbox, Intersect::Rect),
        texts,
    })
}

/// The fill the tspans of the box take from a `color` declaration of its styles
/// (`classBox.ts` 264-276): `color: x` becomes `fill: x`, as the regex match is rewritten. The
/// regex is `color\s*:\s*([^;]*)`, the first match in the joined styles.
fn tspan_style(styles: &str) -> Option<String> {
    let mut from = 0;
    while let Some(found) = styles[from..].find("color") {
        let start = from + found;
        let rest = &styles[start + "color".len()..];
        let after_space = rest.trim_start();
        if let Some(after_colon) = after_space.strip_prefix(':') {
            let value_start = after_colon.len() - after_colon.trim_start().len();
            let value = &after_colon[value_start..];
            let value_end = value.find(';').unwrap_or(value.len());
            let consumed = rest.len() - after_colon.len() + value_start + value_end;
            return Some(format!("fill{}", &rest[..consumed]));
        }
        from = start + "color".len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_attributes_leave_free_form_rows_intact() {
        assert_eq!(
            attribute_columns("Map<K, List<V>> values"),
            Some(("values", "Map<K, List<V>>"))
        );
        assert_eq!(attribute_columns("bool[] flags"), Some(("flags", "bool[]")));
        assert_eq!(attribute_columns("EMPTY"), None);
        assert_eq!(attribute_columns("multi word value"), None);
        assert_eq!(attribute_columns("value: int"), None);
        assert_eq!(attribute_columns("int value = 1"), None);
        assert_eq!(attribute_columns("Map<K, V value"), None);
    }

    #[test]
    fn the_first_annotation_gives_the_role() {
        let with = |annotation: &str| ClassNodeData {
            annotations: vec![annotation.to_owned()],
            ..ClassNodeData::default()
        };
        assert_eq!(role(&with("interface")), Some(Role::Interface));
        assert_eq!(role(&with("Abstract")), Some(Role::Interface));
        assert_eq!(role(&with("enumeration")), Some(Role::Enumeration));
        assert_eq!(role(&with("service")), None);
        assert_eq!(role(&ClassNodeData::default()), None);
    }
}
