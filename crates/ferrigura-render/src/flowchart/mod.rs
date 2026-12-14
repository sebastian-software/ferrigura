//! The flowchart: a port of the reference's unified flowchart renderer on ELK
//! (`diagrams/flowchart/flowRenderer-v3-unified.ts`, `rendering-util/render.ts`,
//! `layout-algorithms/common/index.ts` and `createGraph.ts`).
//!
//! The pipeline follows the reference step by step: `getData`, the edge render data, the measure
//! step (labels and shapes), the elkjs graph, ELK Layered, the post-processing of the result, and
//! the paint. Each step is a module, so that its output can be compared with the reference's. See
//! `docs/diagrams/flowchart.md#the-pipeline`.

mod compact;
pub mod data;
#[doc(hidden)]
pub mod pilot;
pub(crate) mod placement;
pub mod policy;
pub mod style;
#[cfg(feature = "tala")]
mod tala;
pub(crate) mod turns;
#[cfg(feature = "tala")]
pub use tala::{
    render_automatic, render_automatic_with_overrides, render_with_tala, render_with_tala_overrides,
};

use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::value::NumberText;
use ferrigura_text::{
    FontStyle, FontWeight, Run, embed_runs, measure as measure_text, measure_box, text_box,
};

use crate::RenderError;
use crate::a11y;
use crate::context::Context;
use crate::svg::{escape, xlink_declaration};
use crate::unified::geom::BBox;
use crate::unified::pipeline::{self, Measured, cover};
use crate::unified::{Config, Section, edges, markers};

pub use crate::unified::pipeline::ElkStages;

/// `getData` and the measure step of the unified renderer.
fn measure(input: &Context<'_, FlowchartDiagram, Section<'_>>) -> Result<Measured, RenderError> {
    let mut data = data::get_data(input.diagram, input.section, input.globals);
    // `flowRenderer-v3-unified.ts` sets the diagram type on the layout data after `getData`.
    data.diagram_type = markers::FLOWCHART.to_owned();
    pipeline::measure(data, &Config::of(input))
}

/// The graphs of the layout step, for the differential comparison.
///
/// # Errors
///
/// Returns an error if a default font cannot be read or the layout fails.
pub fn elk_stages(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
) -> Result<ElkStages, RenderError> {
    let mut measured = measure(input)?;
    pipeline::lay_out(&mut measured, &Config::of(input))
}

/// Renders a flowchart as an SVG document. The context's section is the flowchart's, with the elk
/// options and the globals of the view; its theme is the one the color scheme chooses.
///
/// # Errors
///
/// Returns an error if a default font cannot be read, a shape is unknown, or the layout fails.
pub fn render(input: &Context<'_, FlowchartDiagram, Section<'_>>) -> Result<String, RenderError> {
    render_with_animation(input, None)
}

/// Renders a flowchart with an optional, self-contained SVG draw animation.
///
/// # Errors
///
/// Returns the errors of [`render`], or an option error if the speed makes the timing overflow.
pub fn render_with_animation(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<crate::animation::Animation>,
) -> Result<String, RenderError> {
    render_with_overrides(input, animation, &|_| false)
}

/// Renders a flowchart with knowledge of the caller's explicit theme variables.
///
/// # Errors
///
/// Returns the errors of [`render_with_animation`].
pub fn render_with_overrides(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<crate::animation::Animation>,
    overridden: &dyn Fn(&str) -> bool,
) -> Result<String, RenderError> {
    let config = Config::of(input);
    let mut measured = measure(input)?;
    pipeline::lay_out_for_render(&mut measured, &config)?;
    paint_measured(input, &measured, &config, animation, overridden)
}

fn paint_measured(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    measured: &Measured,
    config: &Config<'_>,
    animation: Option<crate::animation::Animation>,
    overridden: &dyn Fn(&str) -> bool,
) -> Result<String, RenderError> {
    let id = input.id;
    let painted = pipeline::paint_with_animation(
        measured,
        id,
        config,
        animation,
        pipeline::A11yIds {
            title: !input.diagram.acc_title.is_empty(),
            description: !input.diagram.acc_descr.is_empty(),
        },
    )?;
    let mut bounds = painted.bounds;

    // `insertTitle`: centered over everything drawn so far, `titleTopMargin` above the origin.
    let sans = input
        .text_fonts()
        .face(FontWeight::Normal, FontStyle::Normal)?;
    let title = &input.diagram.title;
    let mut title_svg = String::new();
    let title_font = sans.css_reference().map_or_else(String::new, |family| {
        format!(" style=\"font-family:{family}\"")
    });
    if !title.is_empty() {
        let drawn = bounds.unwrap_or_default();
        let width = measure_text(&sans, title, TITLE_FONT_SIZE)?;
        let ink = measure_box(&sans, title, TITLE_FONT_SIZE)?;
        let text_box = text_box(&sans, TITLE_FONT_SIZE)?;
        let baseline = -(config.section.flowchart.title_top_margin as f64);
        // `text-anchor: middle` at the center (`utils.ts`, `insertTitle`): the title's box starts half
        // its advance left of the center, and its glyphs' box is the box `getBBox` gives.
        let x = drawn.x + drawn.width / 2.0;
        cover(
            &mut bounds,
            BBox::new(
                x - width / 2.0 + ink.left,
                baseline - text_box.top,
                ink.width(),
                text_box.height,
            ),
        );
        title_svg = format!(
            "<text text-anchor=\"middle\" x=\"{}\" y=\"{}\" class=\"flowchartTitleText\"{title_font}>{}</text>",
            NumberText(x),
            NumberText(baseline),
            crate::svg::label_text(title, &sans)
        );
    }

    let mut runs: Vec<Run<'_, '_>> = painted
        .all_labels()
        .flat_map(|label| label.text_runs())
        .collect();
    if !title.is_empty() {
        runs.push(Run {
            text: title,
            face: &sans,
        });
    }
    let families = embed_runs(&runs)?;

    // `setupViewPortForSVG`: the drawn box with `diagramPadding` around it.
    let padding = config.section.flowchart.diagram_padding as f64;
    let drawn = bounds.unwrap_or_default();
    let (view_width, view_height) = (drawn.width + padding * 2.0, drawn.height + padding * 2.0);
    let size_attributes = if config.section.flowchart.use_max_width {
        format!(
            "width=\"100%\" style=\"max-width: {}px;\"",
            NumberText(view_width)
        )
    } else {
        format!(
            "height=\"{}\" width=\"{}\"",
            NumberText(view_height),
            NumberText(view_width)
        )
    };
    let diagram = input.diagram;
    let accessibility = a11y::children(id, &diagram.acc_title, &diagram.acc_descr);
    let accessible_attributes =
        a11y::root_attributes(id, "flowchart-v2", &diagram.acc_title, &diagram.acc_descr);
    let style = style::style_sheet_with_overrides(
        id,
        input.theme,
        input.globals,
        &diagram.classes,
        &families,
        input.section.design,
        overridden,
    );
    let header = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"{xlink} id=\"{id}\" {size_attributes} class=\"flowchart\" viewBox=\"{x} {y} {w} {h}\"{accessible_attributes}>",
        id = escape(id),
        xlink = xlink_declaration(painted.links),
        x = NumberText(drawn.x - padding),
        y = NumberText(drawn.y - padding),
        w = NumberText(view_width),
        h = NumberText(view_height),
    );
    let markers = edges::markers_for(id, input.section.design.is_some());
    let defs = style::look_defs_for(id, input.theme, input.globals, input.section.design);
    let before = [
        header.as_str(),
        &accessibility,
        "<style>",
        &style,
        "</style><g>",
        &markers,
    ];
    let root = painted.root.slices();
    let after = [
        painted.coloured_markers.as_str(),
        "</g>",
        &title_svg,
        &defs,
        "</svg>",
    ];
    let slices = before.into_iter().chain(root).chain(after);
    let mut svg = String::with_capacity(slices.clone().map(str::len).sum());
    for part in slices {
        svg.push_str(part);
    }
    Ok(svg)
}

/// The font size of the title: `.flowchartTitleText` in the flowchart styles.
const TITLE_FONT_SIZE: f64 = 18.0;
