//! Development-only flowchart probes for the geometry harness.

use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_render::RenderError;
use ferrigura_render::context::Context;
use ferrigura_render::flowchart;
use ferrigura_render::unified::Section;
use ferrigura_syntax::{detect_prepared, preprocess};

use crate::{
    DiagramType, LayoutEngine, ParseError, RenderOptions, Renderer, Value, diagrams, with_flowchart,
};

/// The graph a flowchart hands to ELK and the graph ELK returns, as elkjs JSON:
/// `{"elkInput": …, "elkOutput": …}`. For the differential comparison with the reference
/// (`tools/port/geometry/flowchart-geometry.ts`); not part of the interface.
///
/// # Errors
///
/// Returns the errors of [`crate::render_with`] for a flowchart, and an error for any other diagram.
pub fn flowchart_elk_stages(
    text: &str,
    config: &Value,
    options: &RenderOptions,
) -> Result<serde_json::Value, RenderError> {
    let stages = with_flowchart_probe(text, config, options, flowchart::elk_stages)?;
    Ok(serde_json::json!({
        "elkInput": stages.input,
        "elkOutput": stages.output,
    }))
}

/// The flowchart equivalent of a renderer invocation for development-only geometry probes.
///
/// # Errors
/// Returns the errors of [`crate::render_with`] for a flowchart, and an error for any other diagram.
pub fn with_flowchart_probe<T>(
    text: &str,
    config: &Value,
    options: &RenderOptions,
    step: impl FnOnce(&Context<'_, FlowchartDiagram, Section<'_>>) -> Result<T, RenderError>,
) -> Result<T, RenderError> {
    with_flowchart_engine_probe(text, config, options, None, step)
}

/// Paint a captured layout with the same SVG ID as its native engine.
///
/// # Errors
/// Returns the same errors as [`with_flowchart_probe`].
pub fn with_flowchart_engine_probe<T>(
    text: &str,
    config: &Value,
    options: &RenderOptions,
    engine: Option<LayoutEngine>,
    step: impl FnOnce(&Context<'_, FlowchartDiagram, Section<'_>>) -> Result<T, RenderError>,
) -> Result<T, RenderError> {
    let renderer = Renderer::builder(config).with_all().shared();
    let max_edges = renderer.limits(text)?;
    let Some(source) = preprocess::prepare(text)
        .ok()
        .filter(|source| detect_prepared(source) == Some(DiagramType::Flowchart))
    else {
        return Err(RenderError::Parse(ParseError {
            line: 1,
            column: 1,
            message: "not a flowchart".to_owned(),
        }));
    };
    let prepared = renderer.prepare(
        text,
        source,
        options,
        diagrams::flowchart(),
        max_edges,
        engine,
    )?;
    with_flowchart(&prepared, step)
}
