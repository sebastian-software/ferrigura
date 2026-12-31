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
use super::value;

/// How many depths have a color of their own (`jsonHeaderBkg0` to `jsonHeaderBkg11`); the next one
/// starts over.
pub(super) const DEPTHS: usize = 12;

/// The other properties of a shape that a style can set, each with the check of its value.
const SHAPE: [(&str, value::Check); 7] = [
    ("stroke-width", value::is_width),
    ("stroke-dasharray", value::is_dashes),
    ("stroke-dashoffset", value::is_length),
    ("stroke-linecap", value::is_line_cap),
    ("stroke-opacity", value::is_opacity),
    ("fill-opacity", value::is_opacity),
    ("opacity", value::is_opacity),
];

/// What the classes and styles of a value change.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Look<'a> {
    /// `fill`.
    pub fill: Option<&'a str>,
    /// `stroke`.
    pub stroke: Option<&'a str>,
    /// `color`.
    pub color: Option<&'a str>,
    /// `text-decoration`.
    pub decoration: Option<&'a str>,
    /// The properties of [`SHAPE`].
    shape: [Option<&'a str>; SHAPE.len()],
    weight: Option<u16>,
    italic: Option<bool>,
    size: Option<f64>,
}

impl<'a> Look<'a> {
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
        self.fill.is_some() || self.stroke.is_some() || self.shape.iter().any(Option::is_some)
    }

    /// The declarations of the shape besides `fill` and `stroke`.
    pub fn shape(&self) -> String {
        let mut style = String::new();
        for ((property, _), value) in SHAPE.iter().zip(self.shape) {
            if let Some(value) = value {
                let _ = write!(style, "{property}:{value};");
            }
        }
        style
    }

    /// The look of these declarations, of which a later one replaces an earlier one of the same
    /// property. A property that does not apply and a value that CSS does not read are left out.
    fn of(declarations: &'a [String]) -> Self {
        let mut look = Self::default();
        for declaration in declarations {
            look.add(declaration);
        }
        look
    }

    fn add(&mut self, declaration: &'a str) {
        let Some((property, value)) = declaration.split_once(':') else {
            return;
        };
        let property = property.trim().to_ascii_lowercase();
        let value = css_declaration_value(value.trim(), "");
        let value = without_importance(value);
        if value.is_empty() || value.len() > value::LONGEST {
            return;
        }
        let color = value::is_color(value).then_some(value);
        // Nothing is painted, and what is mixed from the color still has one.
        let paint = color.or(value.eq_ignore_ascii_case("none").then_some("transparent"));
        match property.as_str() {
            "fill" | "background" | "background-color" => self.fill = paint.or(self.fill),
            "stroke" | "border-color" => self.stroke = paint.or(self.stroke),
            "color" => self.color = color.or(self.color),
            "text-decoration" => {
                if value::is_decoration(value) {
                    self.decoration = Some(value);
                }
            }
            "font-weight" => match value.to_ascii_lowercase().as_str() {
                "normal" => self.weight = Some(400),
                "bold" | "bolder" => self.weight = Some(700),
                "lighter" => self.weight = Some(300),
                number => {
                    if let Ok(number @ 1..=1000) = number.parse() {
                        self.weight = Some(number);
                    }
                }
            },
            "font-style" => match value.to_ascii_lowercase().as_str() {
                "normal" => self.italic = Some(false),
                "italic" | "oblique" => self.italic = Some(true),
                _ => {}
            },
            "font-size" => {
                if let Some(size) = pixels(value).filter(|size| (1.0..=200.0).contains(size)) {
                    self.size = Some(size);
                }
            }
            _ => {
                for ((name, check), shape) in SHAPE.iter().zip(&mut self.shape) {
                    if *name == property && check(value) {
                        *shape = Some(value);
                    }
                }
            }
        }
    }

    /// Adds what a later look changes.
    fn extend(&mut self, later: &Self) {
        self.fill = later.fill.or(self.fill);
        self.stroke = later.stroke.or(self.stroke);
        self.color = later.color.or(self.color);
        self.decoration = later.decoration.or(self.decoration);
        for (shape, later) in self.shape.iter_mut().zip(later.shape) {
            *shape = later.or(*shape);
        }
        self.weight = later.weight.or(self.weight);
        self.italic = later.italic.or(self.italic);
        self.size = later.size.or(self.size);
    }
}

/// A value without its `!important`: a later declaration wins either way.
fn without_importance(value: &str) -> &str {
    let Some((before, word)) = value.rsplit_once('!') else {
        return value;
    };
    if word.trim_start().eq_ignore_ascii_case("important") {
        before.trim_end()
    } else {
        value
    }
}

/// A length in pixels, with or without its unit.
fn pixels(text: &str) -> Option<f64> {
    let text = text.to_ascii_lowercase();
    text.strip_suffix("px")
        .unwrap_or(&text)
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
}

/// The classes of a diagram by their names.
pub(super) struct Classes<'a>(HashMap<&'a str, Look<'a>>);

impl<'a> Classes<'a> {
    pub fn of(diagram: &'a JsonDiagram) -> Self {
        let mut classes: HashMap<&str, Look<'_>> = HashMap::new();
        for class in &diagram.classes {
            let look = Look::of(&class.styles);
            for id in &class.ids {
                classes.entry(id).or_default().extend(&look);
            }
        }
        Self(classes)
    }

    /// What the classes of a value and then its own styles change. The class `default` is under
    /// those of every box.
    pub fn look(&self, value: &'a JsonValue, is_box: bool) -> Look<'a> {
        let mut look = Look::default();
        let default = is_box.then_some("default");
        for class in default
            .into_iter()
            .chain(value.classes.iter().map(String::as_str))
            .filter_map(|class| self.0.get(class))
        {
            look.extend(class);
        }
        look.extend(&Look::of(&value.styles));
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
