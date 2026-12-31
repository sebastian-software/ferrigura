//! The colors of a JSON diagram: its style sheet, and the classes and styles of its values.
//!
//! Every color is a custom property on the id of the diagram
//! (`docs/decisions/0011-themes-as-css-variables.md`). A class or a style on a box sets other
//! properties on the box's group, which the rules read first.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

use ferrigura_model::json::{JsonDiagram, JsonValue};
use ferrigura_model::theme::{ThemeTokens, Token};
use ferrigura_text::EmbeddedFamily;

use crate::context::ThemeView;
use crate::style::{EDGE_STROKE_WIDTH, NODE_STROKE_WIDTH, Tone};
use crate::svg::{assemble_stylesheet, css_declaration_value};

use super::text::Setting;

/// How many depths have a color of their own (`jsonHeaderBkg0` to `jsonHeaderBkg11`); the next one
/// starts over.
pub(super) const DEPTHS: usize = 12;

/// What the classes and styles of a value change.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Look {
    /// `fill`.
    pub fill: Option<String>,
    /// `stroke`.
    pub stroke: Option<String>,
    /// The other declarations of the shape, each with its `;`.
    pub shape: String,
    /// `color`.
    pub color: Option<String>,
    /// `text-decoration`.
    pub decoration: Option<String>,
    weight: Option<u16>,
    italic: Option<bool>,
    size: Option<f64>,
}

impl Look {
    /// How a text is set that is set as `setting` without this look.
    pub fn setting(&self, setting: Setting) -> Setting {
        Setting {
            weight: self.weight.unwrap_or(setting.weight),
            italic: self.italic.unwrap_or(setting.italic),
            size: self.size.unwrap_or(setting.size),
        }
    }

    /// Whether the look changes the shape.
    pub fn has_shape(&self) -> bool {
        self.fill.is_some() || self.stroke.is_some() || !self.shape.is_empty()
    }

    /// Adds a declaration, which replaces an earlier one of the same property. A property that a
    /// text cannot take, and a value that would end the declaration, are left out.
    fn add(&mut self, declaration: &str) {
        let Some((property, value)) = declaration.split_once(':') else {
            return;
        };
        let property = property.trim().to_ascii_lowercase();
        let value = css_declaration_value(value.trim(), "");
        if value.is_empty() {
            return;
        }
        let bare = value
            .strip_suffix("!important")
            .map_or(value, str::trim_end);
        match property.as_str() {
            "fill" | "background" | "background-color" => self.fill = Some(value.to_owned()),
            "stroke" | "border-color" => self.stroke = Some(value.to_owned()),
            "color" => self.color = Some(value.to_owned()),
            "text-decoration" => self.decoration = Some(value.to_owned()),
            "font-weight" => match bare {
                "normal" => self.weight = Some(400),
                "bold" | "bolder" => self.weight = Some(700),
                "lighter" => self.weight = Some(300),
                number => {
                    if let Ok(number @ 1..=1000) = number.parse() {
                        self.weight = Some(number);
                    }
                }
            },
            "font-style" => {
                self.italic = Some(bare.starts_with("italic") || bare.starts_with("oblique"));
            }
            "font-size" => {
                if let Some(size) = pixels(bare).filter(|size| (1.0..=200.0).contains(size)) {
                    self.size = Some(size);
                }
            }
            "stroke-width" | "stroke-dasharray" | "stroke-dashoffset" | "stroke-linecap"
            | "stroke-opacity" | "fill-opacity" | "opacity" => {
                if let Some(at) = self
                    .shape
                    .split_inclusive(';')
                    .scan(0, |start, declaration| {
                        let from = *start;
                        *start += declaration.len();
                        Some((from..*start, declaration))
                    })
                    .find(|(_, declaration)| {
                        declaration
                            .strip_prefix(property.as_str())
                            .is_some_and(|rest| rest.starts_with(':'))
                    })
                    .map(|(range, _)| range)
                {
                    self.shape.replace_range(at, "");
                }
                let _ = write!(self.shape, "{property}:{value};");
            }
            _ => {}
        }
    }
}

/// A length in pixels, with or without its unit.
fn pixels(text: &str) -> Option<f64> {
    let text = text.trim();
    text.strip_suffix("px")
        .unwrap_or(text)
        .trim_end()
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
}

/// The classes of a diagram.
pub(super) struct Classes<'a>(HashMap<&'a str, &'a [String]>);

impl<'a> Classes<'a> {
    pub fn of(diagram: &'a JsonDiagram) -> Self {
        Self(
            diagram
                .classes
                .iter()
                .map(|class| (class.id.as_str(), class.styles.as_slice()))
                .collect(),
        )
    }

    /// What the classes of a value and then its own styles change. The class `default` is under
    /// those of every box.
    pub fn look(&self, value: &JsonValue, is_box: bool) -> Look {
        let mut look = Look::default();
        let default = is_box.then_some("default");
        for styles in default
            .into_iter()
            .chain(value.classes.iter().map(String::as_str))
            .filter_map(|class| self.0.get(class).copied())
            .chain([value.styles.as_slice()])
        {
            for declaration in styles {
                look.add(declaration);
            }
        }
        look
    }
}

/// The custom properties that a token of the theme sets, with the token.
fn color_tokens(tokens: &ThemeTokens) -> [(&'static str, &Token); 18] {
    [
        ("mainBkg", &tokens.main_bkg),
        ("nodeBorder", &tokens.node_border),
        ("lineColor", &tokens.line_color),
        ("textColor", &tokens.text_color),
        ("nodeTextColor", &tokens.node_text_color),
        ("titleColor", &tokens.title_color),
        ("jsonBox", &tokens.json_box_bkg),
        ("jsonTitle", &tokens.json_header_text_color),
        ("jsonSeparator", &tokens.json_row_separator),
        ("jsonKey", &tokens.json_key_color),
        ("jsonString", &tokens.json_string_color),
        ("jsonNumber", &tokens.json_number_color),
        ("jsonBoolean", &tokens.json_boolean_color),
        ("jsonNull", &tokens.json_null_color),
        ("jsonSummary", &tokens.json_summary_color),
        ("jsonSwatch", &tokens.json_swatch_border),
        ("jsonEdge", &tokens.json_edge_color),
        ("jsonFold", &tokens.json_collapsed_color),
    ]
}

/// The fill of a header: blue over the fill of its box.
const HEADER: &str =
    "var(--jsonHead,color-mix(in srgb,var(--jsonBlue) 15%,var(--jsonFill,var(--jsonBox))))";

/// The style sheet, with the font faces of `families` first. `size` is the font size.
pub(super) fn style_element(
    id: &str,
    theme: ThemeView<'_>,
    tone: Tone,
    family: &str,
    families: &[EmbeddedFamily],
    size: f64,
) -> String {
    let mut css = String::with_capacity(3 * 1024);
    let block = |tokens: &ThemeTokens, tone| {
        let mut out = String::new();
        write_properties(&mut out, id, tokens, tone);
        out
    };
    match theme.dark {
        None => css.push_str(&block(theme.light, tone)),
        Some(dark) => css.push_str(&crate::scheme::both(
            &block(theme.light, Tone::Light),
            &block(dark, Tone::Dark),
        )),
    }
    let line = format!(
        "var(--jsonStroke,var(--jsonLine,color-mix(in srgb,var(--nodeBorder) 52%,{HEADER})))"
    );
    let ink = "var(--jsonInk,var(--json";
    let _ = write!(
        css,
        "#{id}{{font-family:{family};font-size:{size}px;fill:var(--jsonKey);}}\
#{id} .json-card{{fill:var(--jsonFill,var(--jsonBox));stroke:{line};stroke-width:{NODE_STROKE_WIDTH};}}\
#{id} .json-header,#{id} .json-closed{{fill:{HEADER};}}\
#{id} .json-divider{{stroke:var(--jsonStroke,var(--jsonLine,var(--jsonDivider)));stroke-width:1px;}}\
#{id} .json-title{{fill:{ink}Title,var(--jsonKey)));}}\
#{id} .json-key{{fill:{ink}Key));}}\
#{id} .json-index{{fill:{ink}Muted));}}\
#{id} .json-string{{fill:{ink}String));}}\
#{id} .json-number{{fill:{ink}Number));}}\
#{id} .json-boolean{{fill:{ink}Boolean));}}\
#{id} .json-null{{fill:{ink}Null,var(--jsonMuted)));font-style:italic;}}\
#{id} .json-summary{{fill:{ink}Summary,var(--jsonMuted)));}}\
#{id} .json-band{{fill:var(--jsonRowFill,none);stroke:var(--jsonRowStroke,none);stroke-width:1px;}}\
#{id} .json-swatch{{stroke:var(--jsonSwatch,var(--nodeBorder));stroke-width:1px;}}\
#{id} .json-edge{{fill:none;stroke:var(--jsonEdge,var(--lineColor));stroke-width:{EDGE_STROKE_WIDTH};}}\
#{id} .json-port{{fill:var(--jsonFill,var(--jsonBox));stroke:var(--jsonStroke,var(--jsonEdge,var(--lineColor)));stroke-width:{EDGE_STROKE_WIDTH};}}\
#{id} .json-fold{{fill:var(--jsonFill,var(--jsonBox));stroke:var(--jsonFold,var(--jsonMuted));stroke-width:{NODE_STROKE_WIDTH};}}"
    );
    if !theme.light.json_row_separator.is_absent() {
        let _ = write!(
            css,
            "#{id} .json-separator{{stroke:var(--jsonSeparator);stroke-width:1px;}}"
        );
    }
    assemble_stylesheet(id, families, css, true)
}

fn write_properties(out: &mut String, id: &str, tokens: &ThemeTokens, tone: Tone) {
    let blue = tone.blue();
    let _ = write!(out, "#{id}{{");
    for (name, token) in color_tokens(tokens) {
        let set = token.text();
        let color: Option<Cow<'_, str>> = match (&set, name, tone) {
            (Some(color), _, _) => Some(Cow::Borrowed(color)),
            (None, "jsonBox", _) => Some(Cow::Borrowed("var(--mainBkg)")),
            (None, "jsonKey", _) => Some(Cow::Borrowed("var(--nodeTextColor,var(--textColor))")),
            (None, "jsonString", Tone::Light) => Some(Cow::Borrowed("#156346")),
            (None, "jsonString", Tone::Dark) => Some(Cow::Borrowed("#9BDAB8")),
            (None, "jsonNumber", _) => Some(Cow::Borrowed(blue.ink)),
            (None, "jsonBoolean", Tone::Light) => Some(Cow::Borrowed("#8D400F")),
            (None, "jsonBoolean", Tone::Dark) => Some(Cow::Borrowed("#F4BEA0")),
            _ => None,
        };
        if let Some(color) = color {
            let _ = write!(
                out,
                "--{name}:{};",
                css_declaration_value(&color, "inherit")
            );
        }
    }
    let divider = match tone {
        Tone::Light => "#D2DAE6",
        Tone::Dark => "#3B5166",
    };
    let _ = write!(
        out,
        "--jsonMuted:var(--titleColor,var(--jsonKey));--jsonBlue:{};--jsonDivider:{divider};}}",
        blue.overlay
    );
    for depth in 0..DEPTHS {
        let header = tokens.json_header_bkg.get(depth).text();
        let border = tokens.json_border.get(depth).text();
        if header.is_none() && border.is_none() {
            continue;
        }
        let _ = write!(out, "#{id} .json-depth-{depth}{{");
        for (name, color) in [("jsonHead", header), ("jsonLine", border)] {
            if let Some(color) = color {
                let _ = write!(
                    out,
                    "--{name}:{};",
                    css_declaration_value(&color, "inherit")
                );
            }
        }
        out.push('}');
    }
}
