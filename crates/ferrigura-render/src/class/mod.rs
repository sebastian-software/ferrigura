//! The class diagram: a port of the unified renderer with the class `getData`
//! (`diagrams/class/classRenderer-v3-unified.ts`, `classDb.ts`). See
//! `docs/diagrams/class.md#layout-and-rendering`.

pub mod data;
pub mod member;
pub mod style;
pub mod tree;

use ferrigura_model::class::ClassDiagram;
use ferrigura_text::{
    FontStyle, FontWeight, Run, embed_runs, measure as measure_text, measure_box, text_box,
};

use crate::RenderError;
use crate::context::Context;
use crate::svg::number;
use crate::unified::geom::BBox;
use crate::unified::markers;
use crate::unified::pipeline::{self, cover};
use crate::unified::{Config, Section};

/// The padding of the viewBox around the drawing: `setupViewPortForSVG(svg, 8, ...)`
/// (`classRenderer-v3-unified.ts` 75).
const VIEWPORT_PADDING: f64 = 8.0;

/// The font size of the title: `.classTitleText` in the class styles.
const TITLE_FONT_SIZE: f64 = 18.0;

/// Renders the diagram to an SVG document.
///
/// # Errors
///
/// Returns an error if a default font cannot be read, a shape is unknown, or the layout fails.
pub fn render(input: &Context<'_, ClassDiagram, Section<'_>>) -> Result<String, RenderError> {
    let config = Config::of(input);
    let id = input.id;
    let diagram = input.diagram;

    let mut data = data::get_data(diagram, input.section, input.globals, input.theme.light);
    // Mermaid 13 reads a class diagram's labels as plain text by default, so that a private
    // member written `- String id` is no list item (`markdownAlwaysOn`, its D938).
    data.read_labels(
        input
            .globals
            .markdown_always_on(input.section.class.markdown_always_on, false),
        true,
    );
    data.place_titles(
        input
            .globals
            .group_title_position(input.section.class.group_title_position.as_deref(), true),
    );
    // `classRenderer-v3-unified.ts` 59: the diagram type names the markers and their class.
    data.diagram_type = markers::CLASS.to_owned();
    let tone = input.section.tone;
    orient_relations(&mut data);
    data.merge_edges = crate::flowchart::merge::wanted(&config);
    let mut measured = pipeline::measure(data, &config)?;
    pipeline::lay_out_for_render(&mut measured, &config)?;
    let painted = pipeline::paint_with_animation(
        &measured,
        id,
        &config,
        None,
        pipeline::A11yIds {
            title: !diagram.acc_title.is_empty(),
            description: !diagram.acc_descr.is_empty(),
        },
    )?;
    let mut bounds = painted.bounds;

    // `utils.insertTitle` (`classRenderer-v3-unified.ts` 68-73): centered over what is drawn, the
    // state section's `titleTopMargin` above the origin.
    let sans = input
        .text_fonts()
        .face(FontWeight::Normal, FontStyle::Normal)?;
    let title = &diagram.title;
    let mut title_svg = String::new();
    let title_font = sans.css_reference().map_or_else(String::new, |family| {
        format!(" style=\"font-family:{family}\"")
    });
    if !title.is_empty() {
        let drawn = bounds.unwrap_or_default();
        let width = measure_text(&sans, title, TITLE_FONT_SIZE)?;
        let ink = measure_box(&sans, title, TITLE_FONT_SIZE)?;
        let text_box = text_box(&sans, TITLE_FONT_SIZE)?;
        let margin = input.section.state.title_top_margin as f64;
        let centre = drawn.x + drawn.width / 2.0;
        let baseline = -margin;
        cover(
            &mut bounds,
            BBox::new(
                centre - width / 2.0 + ink.left,
                baseline - text_box.top,
                ink.width(),
                text_box.height,
            ),
        );
        title_svg = format!(
            "<text text-anchor=\"middle\" x=\"{}\" y=\"{}\" class=\"classDiagramTitleText\"{title_font}>{}</text>",
            number(centre),
            number(baseline),
            crate::svg::label_text(title, &sans),
        );
    }

    let mut runs: Vec<Run<'_, '_>> = painted
        .all_labels()
        .flat_map(|label| label.text_runs())
        .collect();
    for shape in measured.shapes.values() {
        for text in &shape.texts {
            runs.extend(text.text_runs());
        }
    }
    if !title.is_empty() {
        runs.push(Run {
            text: title,
            face: &sans,
        });
    }
    let families = embed_runs(&runs)?;

    // `setupViewPortForSVG`: the drawn box with the padding around it.
    let drawn = bounds.unwrap_or_default();
    let (view_width, view_height) = (
        drawn.width + VIEWPORT_PADDING * 2.0,
        drawn.height + VIEWPORT_PADDING * 2.0,
    );
    let style = style::style_sheet(id, input.theme, &families, tone);
    let markers = markers::class_markers(id);
    let defs = style::defs(id, tone);
    Ok(pipeline::assemble_svg(&pipeline::SvgDocument {
        id,
        svg_class: "classDiagram",
        aria_role_description: "classDiagram",
        acc_title: &diagram.acc_title,
        acc_descr: &diagram.acc_descr,
        // `conf.useMaxWidth ?? true` of the state section (`classRenderer-v3-unified.ts` 75).
        use_max_width: input.section.state.use_max_width,
        view_x: drawn.x - VIEWPORT_PADDING,
        view_y: drawn.y - VIEWPORT_PADDING,
        view_width,
        view_height,
        style: &style,
        markers: &markers,
        painted: &painted,
        title_svg: &title_svg,
        defs: &defs,
    }))
}

/// Turns each relation whose whole or general end is its second one, in the default rendering
/// (`docs/decisions/0023-the-default-rendering.md`): the layout runs an edge from its start to its
/// end, so `Dog --|> Animal` would put the parent below its child and `Wheel --* Car` the whole
/// below its part. A relation with a triangle or a diamond at its end and none at its start is
/// drawn from the other end: its ends, its markers and its cardinalities change places, and the
/// drawing says the same. A relation with such a marker at both ends, or with none, keeps the
/// direction it is written in.
fn orient_relations(data: &mut crate::unified::data::LayoutData) {
    let general = |arrow: &str| matches!(arrow, "extension" | "composition" | "aggregation");
    for edge in &mut data.edges {
        if general(&edge.arrow_type_end) && !general(&edge.arrow_type_start) {
            std::mem::swap(&mut edge.start, &mut edge.end);
            std::mem::swap(&mut edge.arrow_type_start, &mut edge.arrow_type_end);
            std::mem::swap(&mut edge.start_label_right, &mut edge.end_label_left);
        }
    }
}
