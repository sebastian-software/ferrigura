//! The JSON diagram and the YAML diagram: a document as boxes of keys and values, joined by lines.
//! What is drawn is described in `docs/diagrams/json.md` and `docs/diagrams/yaml.md`.
//!
//! The document becomes boxes of rows (`boxes`), their texts are set (`text`, `card`), the
//! boxes are arranged as a tree (`layout`) and drawn (`draw`) with the colors of the theme and of
//! the diagram's classes (`style`).

mod alias;
mod boxes;
mod card;
mod draw;
mod layout;
mod stroke;
mod style;
mod text;
mod value;

use ferrigura_model::config::JsonDiagramConfig;
use ferrigura_model::json::JsonDiagram;
use ferrigura_model::value::NumberText;
use ferrigura_text::{FontStyle, FontWeight, embed_runs};

use crate::RenderError;
use crate::a11y;
use crate::context::Context;
use crate::style::Tone;
use crate::svg::escape;

/// What the JSON renderer reads besides its diagram and the globals.
#[derive(Debug, Clone, Copy)]
pub struct JsonSection<'a> {
    /// The JSON section of the configuration.
    pub config: &'a JsonDiagramConfig,
    /// The tone of the rendering (`docs/decisions/0023-the-default-rendering.md`).
    pub tone: Tone,
    /// The type of the diagram in its `aria-roledescription`: `json` or `yaml`.
    pub name: &'a str,
}

/// The font size when the theme names none, in pixels.
const FONT_SIZE: f64 = 14.0;

/// Renders the diagram to an SVG document.
///
/// # Errors
///
/// Returns an error if a font cannot be read or subset.
pub fn render(input: &Context<'_, JsonDiagram, JsonSection<'_>>) -> Result<String, RenderError> {
    let config = input.section.config;
    let diagram = input.diagram;
    let fonts = input.text_fonts();
    let regular = fonts.face(FontWeight::Normal, FontStyle::Normal)?;
    let size = input
        .theme
        .light
        .font_size
        .px()
        .filter(|size| *size > 0.0)
        .unwrap_or(FONT_SIZE);

    let boxes = boxes::of(diagram, config.collapse_depth);
    let classes = style::Classes::of(diagram);
    let mut setter = text::Setter::new(fonts, config.max_value_width.max(1.0));
    let cards = boxes
        .iter()
        .map(|of| card::set(of, &classes, size, &mut setter))
        .collect::<Result<Vec<_>, _>>()?;
    let separators = [Some(input.theme.light), input.theme.dark]
        .into_iter()
        .flatten()
        .any(|tokens| !tokens.json_row_separator.is_absent());
    let direction = draw::Direction::parse(&diagram.direction);
    let drawing = draw::draw(&cards, direction, size, separators);

    // The regular face comes first, as the style sheet names its family for the whole diagram.
    let mut runs: Vec<_> = cards
        .iter()
        .flat_map(|card| {
            let title = card
                .title
                .iter()
                .chain(card.folded.iter().map(|(text, _)| text));
            let rows = card
                .rows
                .iter()
                .flat_map(|row| row.key.iter().chain([&row.value]));
            title.chain(rows)
        })
        .flat_map(text::Text::runs)
        .collect();
    runs.sort_by_key(|run| !std::ptr::eq(run.face, &*regular));
    let families = embed_runs(&runs)?;
    let family = regular.css_reference().unwrap_or_else(|| {
        families
            .first()
            .map(|family| family.css_family.clone())
            .unwrap_or_default()
    });
    let style = style::style_element(
        input.id,
        input.theme,
        input.section.tone,
        &family,
        &families,
        size,
        drawing.has_references,
    );
    let (width, height) = (NumberText(drawing.width), NumberText(drawing.height));
    let attributes = if config.use_max_width {
        format!(" width=\"100%\" style=\"max-width: {width}px;\"")
    } else {
        format!(" height=\"{height}\" width=\"{width}\"")
    };
    let (title, description) = (&diagram.acc_title, &diagram.acc_descr);
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" id=\"{id}\"{attributes} viewBox=\"0 0 {width} {height}\"{roles}>{accessibility}{style}{body}</svg>",
        id = escape(input.id),
        roles = a11y::root_attributes(input.id, input.section.name, title, description),
        accessibility = a11y::children(input.id, title, description),
        body = drawing.body,
    ))
}
