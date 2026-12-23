//! The flowchart: a port of the reference's unified flowchart renderer on ELK
//! (`diagrams/flowchart/flowRenderer-v3-unified.ts`, `rendering-util/render.ts`,
//! `layout-algorithms/common/index.ts` and `createGraph.ts`).
//!
//! The pipeline follows the reference step by step: `getData`, the edge render data, the measure
//! step (labels and shapes), the elkjs graph, ELK Layered, the post-processing of the result, and
//! the paint. Each step is a module, so that its output can be compared with the reference's. See
//! `docs/diagrams/flowchart.md#the-pipeline`.

mod compact;
pub(crate) mod connectors;
pub mod data;
pub(crate) mod merge;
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
    render_automatic, render_automatic_with_overrides, render_with_tala,
    render_with_tala_if_supported, render_with_tala_overrides,
};

use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::value::NumberText;
use ferrigura_text::{
    FontStyle, FontWeight, Run, embed_runs, measure as measure_text, measure_box, text_box,
};

use crate::RenderError;
use crate::context::Context;
use crate::unified::geom::BBox;
use crate::unified::pipeline::{self, Measured, cover};
use crate::unified::{Config, Section, edges, markers};

pub use crate::unified::pipeline::ElkStages;

/// `getData` and the measure step of the unified renderer. With `elk`, for a diagram that ELK lays
/// out, the edges that meet one side of a node alike run together ([`merge`]) where the view asks
/// for it. TALA does not.
fn measure(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    elk: bool,
) -> Result<Measured, RenderError> {
    measure_cut(input, elk, &connectors::Plan::default())
}

/// [`measure`] with the edges that `plan` cuts cut into connectors ([`connectors::cut`]).
fn measure_cut(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    elk: bool,
    plan: &connectors::Plan,
) -> Result<Measured, RenderError> {
    let mut data = data::get_data(input.diagram, input.section, input.globals);
    // Mermaid 13 reads a flowchart's labels as plain text unless they are markdown strings.
    data.read_labels(
        input
            .globals
            .markdown_always_on(input.section.flowchart.markdown_always_on, false),
        false,
    );
    // Mermaid 13 places a subgraph's title by its own `titlePosition`, then the configuration.
    data.place_titles(input.globals.group_title_position(
        input.section.flowchart.group_title_position.as_deref(),
        true,
    ));
    // `flowRenderer-v3-unified.ts` sets the diagram type on the layout data after `getData`.
    data.diagram_type = markers::FLOWCHART.to_owned();
    let config = Config::of(input);
    data.merge_edges = elk && merge::wanted(&config);
    if elk && !plan.is_empty() {
        connectors::cut(&mut data, plan, input.id);
    }
    pipeline::measure(data, &config)
}

/// The graphs of the layout step, for tests and development probes.
///
/// # Errors
///
/// Returns an error if a default font cannot be read or the layout fails.
pub fn elk_stages(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
) -> Result<ElkStages, RenderError> {
    let mut measured = measure(input, true)?;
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
    let measured = lay_out_with_connectors(input, &config)?;
    paint_measured(input, &measured, &config, animation, overridden)
}

/// Measures and lays out a flowchart for ELK, with its connectors ([`connectors`]): the airports
/// and the edges its shape data marks are cut, and with `elk.connectors` the automatic choice
/// makes more airports where that clearly pays. Without marks, and without a node the automatic
/// choice could take, this is one measure and one layout.
///
/// The automatic choice lays the diagram out whole first, reads its candidates off that drawing
/// ([`connectors::candidates`]) and tries them one at a time, the most promising first: each try
/// is one more layout with the candidate made an airport, and it stays when [`connectors::pays`]
/// against the drawing before and its markers stand clear. The airports, marked and automatic,
/// are at most [`connectors::MAX_AIRPORTS`], and at most [`connectors::MAX_TRIALS`] are tried, so a
/// render runs at most five layouts.
///
/// # Errors
///
/// Returns the errors of the measure and the layout.
fn lay_out_with_connectors(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    config: &Config<'_>,
) -> Result<Measured, RenderError> {
    let mut measured = measure(input, true)?;
    let marked = if connectors::drawn(config) {
        connectors::marked(&measured.data)
    } else {
        connectors::Plan::default()
    };
    // The automatic choice runs only where a node could be taken at all.
    let open = connectors::automatic(config)
        && !connectors::open_hubs(&measured.data, &marked).is_empty()
        && marked.airports.len() < connectors::MAX_AIRPORTS;
    if !open {
        return if marked.is_empty() {
            pipeline::lay_out_for_render(&mut measured, config).map(|()| measured)
        } else {
            lay_out_cut(input, config, &marked).map(|(cut, _)| cut)
        };
    }
    pipeline::lay_out_for_render(&mut measured, config)?;
    // Read off the whole drawing, where every edge still ends at its target.
    let candidates = connectors::candidates(&measured.data, &marked);
    let mut plan = marked;
    if !plan.is_empty() {
        measured = lay_out_cut(input, config, &plan)?.0;
    }
    let mut metrics = connectors::Metrics::of(&measured.data);
    let tries = connectors::MAX_TRIALS.min(connectors::MAX_AIRPORTS - plan.airports.len());
    for candidate in candidates.into_iter().take(tries) {
        let trial_plan = plan.with_airport(&candidate, connectors::DEFAULT_READING);
        let (trial, markers) = lay_out_cut(input, config, &trial_plan)?;
        let trial_metrics = connectors::Metrics::of(&trial.data);
        if connectors::pays(&metrics, &trial_metrics) && markers.clear(&trial.data) {
            measured = trial;
            metrics = trial_metrics;
            plan = trial_plan;
        }
    }
    Ok(measured)
}

/// Measures the flowchart with the edges that `plan` cuts cut into connectors and lays it out with
/// the markers beside their nodes ([`connectors::Markers`]). Returns the layout and the markers.
///
/// # Errors
///
/// Returns the errors of the measure and the layout.
fn lay_out_cut(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    config: &Config<'_>,
    plan: &connectors::Plan,
) -> Result<(Measured, connectors::Markers), RenderError> {
    let mut measured = measure_cut(input, true, plan)?;
    let markers = connectors::Markers::take_out(&mut measured.data);
    let airports: Vec<String> = plan.airports.iter().map(|(id, _)| id.clone()).collect();
    pipeline::lay_out_adjusted(
        &mut measured,
        config,
        &markers.reserved(),
        |graph, data, state| {
            connectors::place_apart(graph, data, &airports);
            markers.put_back(graph, data, state);
            true
        },
    )?;
    Ok((measured, markers))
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
    let diagram = input.diagram;
    let style = style::style_sheet_with_overrides(
        id,
        input.theme,
        input.globals,
        &diagram.classes,
        &families,
        input.section.tone,
        overridden,
        measured
            .data
            .nodes
            .iter()
            .any(crate::unified::shapes::is_connector),
    );
    let markers = edges::markers(id);
    let defs = style::shadow_defs(id, input.section.tone);
    Ok(pipeline::assemble_svg(&pipeline::SvgDocument {
        id,
        svg_class: "flowchart",
        aria_role_description: "flowchart-v2",
        acc_title: &diagram.acc_title,
        acc_descr: &diagram.acc_descr,
        use_max_width: config.section.flowchart.use_max_width,
        view_x: drawn.x - padding,
        view_y: drawn.y - padding,
        view_width,
        view_height,
        style: &style,
        markers: &markers,
        painted: &painted,
        title_svg: &title_svg,
        defs: &defs,
    }))
}

/// The font size of the title: `.flowchartTitleText` in the flowchart styles.
const TITLE_FONT_SIZE: f64 = 18.0;
