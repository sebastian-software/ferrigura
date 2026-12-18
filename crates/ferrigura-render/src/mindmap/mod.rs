//! The mindmap diagram: a port of `diagrams/mindmap/mindmapRenderer.ts` (`draw`), `mindmapDb.ts`
//! `getData`, `styles.ts` and the layout renderers of `rendering-util/layout-algorithms/cose-bilkent`
//! and the tidy tree, on the unified shapes (`unified/shapes`). The research is in
//! `docs/diagrams/mindmap.md#layout-and-rendering`.
//!
//! The steps follow the reference: the layout data is built (`data`), each node is measured with its
//! shape and its Markdown label, the layout engine places the nodes and gives the edges their points
//! (`layout`), the diagram is painted (`paint`), and the root `svg` takes the box the drawing covers.
//! Labels are SVG text (decision 0009).

pub mod data;
mod design;
mod layout;
mod paint;
mod palette;
mod style;

use crate::context::Context;
use crate::unified::{Config, Section};
use ferrigura_model::config::MindmapDiagramConfig;
use ferrigura_model::mindmap::MindmapDiagram;
use ferrigura_text::{EmbeddedFamily, Run, embed_runs};

use crate::RenderError;
use crate::a11y;
use crate::common::Element;
use crate::common::viewbox::{BBox as ViewBox, setup_graph_viewbox};
use crate::flowchart::style::look_defs;
use crate::svg::{escape, number};
use crate::unified::pipeline;

/// The XML namespace of the root element.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// The font size when the theme has none (`createText`'s default, the reference's `fontSize` of 16).
const DEFAULT_FONT_SIZE: f64 = 16.0;

/// The configuration of the mindmap renderer: its own section, and the sections of the unified renderer
/// that the nodes and the edges read.
#[derive(Debug, Clone, Copy)]
pub struct MindmapSection<'a> {
    /// The `mindmap` section.
    pub mindmap: &'a MindmapDiagramConfig,
    /// The sections that the unified renderer reads.
    pub unified: Section<'a>,
    /// The tone of the default rendering's look, when the render draws in it: its colors, outlines
    /// and edge widths (`docs/decisions/0023-the-default-rendering.md`). It is the look only; the
    /// layout reads `unified`.
    pub look: Option<crate::design::Tone>,
}

/// Renders the diagram to an SVG document.
///
/// # Errors
///
/// Returns an error if a default font cannot be read, a shape is unknown, or the layout fails (the
/// tidy tree on a cycle; cose-bilkent on a graph that is not a forest).
pub fn render(
    input: &Context<'_, MindmapDiagram, MindmapSection<'_>>,
) -> Result<String, RenderError> {
    render_with_animation(input, None)
}

/// Renders a mindmap with optional root-to-branch draw animation.
///
/// # Errors
/// Returns the errors of [`render`], or an option error if the speed overflows the timing.
pub fn render_with_animation(
    input: &Context<'_, MindmapDiagram, MindmapSection<'_>>,
    animation: Option<crate::animation::Animation>,
) -> Result<String, RenderError> {
    render_with_overrides(input, animation, &|_| false)
}

/// Renders with the names of user-specified theme colors, which take precedence over automatic colors.
///
/// # Errors
/// Returns the errors of [`render_with_animation`].
pub fn render_with_overrides(
    input: &Context<'_, MindmapDiagram, MindmapSection<'_>>,
    animation: Option<crate::animation::Animation>,
    overrides: &dyn Fn(&str) -> bool,
) -> Result<String, RenderError> {
    // A tree without a root draws nothing: the reference returns after the placeholder `svg`
    // (`mindmapRenderer.ts` 53-56), which keeps no class, viewBox or style.
    if input.diagram.root.is_none() {
        return Ok(format!(
            "<svg xmlns=\"{SVG_NAMESPACE}\" id=\"{id}\"{accessible}><g></g>{animation}</svg>",
            id = escape(input.id),
            accessible = a11y::root_attributes(input.id, "mindmap", "", ""),
            animation = animation
                .map(|options| crate::animation::Drawing::new(input.id, options).finish())
                .unwrap_or_default(),
        ));
    }

    // `getData` and the overrides of the shapes (`mindmapRenderer.ts` 58-74), then the measure step:
    // every node's shape and label, and the sizes of their groups.
    let (mut data, count) = data::build(
        input.diagram,
        input.globals,
        input.section.mindmap,
        input
            .section
            .look
            .map(|_| input.theme.light.font_size.px().unwrap_or(14.0)),
    );
    let bare_root = data
        .nodes
        .first()
        .is_some_and(|node| node.node_type.as_deref() == Some("mindmapRoot"));
    if input.section.unified.design.is_some() {
        design::pad_by_depth(&mut data);
    }
    let unified = Config {
        fonts: input.text_fonts(),
        section: input.section.unified,
        globals: input.globals,
        theme: input.theme.light,
    };
    let mut measured = pipeline::measure(data, &unified)?;

    // The layout: the name the configuration gives, or cose-bilkent for the names that are not
    // registered (`mindmapRenderer.ts` 47-49). The default rendering lays the tree out around its
    // root in place of cose-bilkent; a tidy tree or an ELK layout named in the configuration is the
    // user's choice and stays.
    match layout::of(&input.globals.layout) {
        layout::Layout::CoseBilkent
            if input.section.unified.design.is_some() && design::lay_out(&mut measured.data) => {}
        layout::Layout::CoseBilkent => layout::cose(&mut measured.data)?,
        layout::Layout::TidyTree => layout::tidy(&mut measured.data)?,
        layout::Layout::Elk => {
            pipeline::lay_out_for_render(&mut measured, &unified)?;
        }
    }

    let painted = paint::paint(&measured, input.id, animation)?;

    // The fonts: every glyph of every label, in the faces the labels use.
    let mut runs: Vec<Run<'_, '_>> = Vec::new();
    for node in &measured.data.nodes {
        if let Some(shape) = measured.shapes.get(&node.id) {
            if let Some(label) = &shape.label {
                runs.extend(label.text_runs());
            }
            for text in &shape.texts {
                runs.extend(text.text_runs());
            }
        }
    }
    let families: Vec<EmbeddedFamily> = embed_runs(&runs)?;
    let font_family = families.first().map_or_else(
        || {
            input
                .theme
                .light
                .font_family
                .text()
                .unwrap_or_else(|| "sans-serif".to_owned())
        },
        |family| family.css_family.clone(),
    );
    let font_size = input
        .theme
        .light
        .font_size
        .px()
        .unwrap_or(DEFAULT_FONT_SIZE);
    let style = crate::common::style::base_style_sheet(
        input.id,
        input.theme,
        &font_family,
        &format!("{}px", number(font_size)),
        &families,
        &match input.section.look {
            Some(tone) => {
                style::design_rules(input.id, input.theme, tone, count, bare_root, overrides)
            }
            None => style::own_rules(input.id, input.theme.light, &input.globals.look),
        },
    );

    // `setupViewPortForSVG` (`mindmapRenderer.ts` 110-115): the class, the size and the viewBox from
    // the box of the drawing, with `mindmap.padding` on each side.
    let bounds = painted.bounds.unwrap_or_default();
    let mut root = Element::new("svg")
        .with("id", input.id.to_owned())
        .with("xmlns", SVG_NAMESPACE)
        .with("class", "mindmapDiagram");
    setup_graph_viewbox(
        &mut root,
        ViewBox {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
        },
        input.section.mindmap.padding,
        input.section.mindmap.use_max_width,
    );
    root.set("role", a11y::SVG_ROLE);
    root.set("aria-roledescription", "mindmap");

    // The root group is the one `mermaidAPI` appends (`mermaidAPI.ts` 419); the look's shadow and
    // gradient definitions come after it (`insertLookDefs`).
    let defs = look_defs(input.id, input.theme, input.globals);
    let root = root.raw_text(format!(
        "<style>{style}</style><g>{group}</g>{defs}",
        group = painted.root,
    ));
    Ok(root.render())
}
