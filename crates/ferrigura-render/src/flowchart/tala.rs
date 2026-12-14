//! Adapts Ferrigura's measured flowchart data to the TALA engine.

use ferrigura_model::flowchart::FlowchartDiagram;

use crate::RenderError;
use crate::animation::Animation;
use crate::context::Context;
use crate::unified::pipeline::Measured;
use crate::unified::{Config, Section};

/// Draws a flowchart with the TALA engine and the normal painter.
///
/// # Errors
/// Returns a layout error for unsupported or invalid geometry and the usual render errors.
pub fn render_with_tala(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<Animation>,
) -> Result<String, RenderError> {
    let config = Config::of(input);
    let mut measured = super::measure(input)?;
    lay_out(&mut measured, &config)?;
    super::paint_measured(input, &measured, &config, animation)
}

pub(super) fn lay_out(measured: &mut Measured, config: &Config<'_>) -> Result<bool, RenderError> {
    solve(measured, config, false)
}

fn solve(
    measured: &mut Measured,
    config: &Config<'_>,
    automatic: bool,
) -> Result<bool, RenderError> {
    let mut graph = ferrigura_tala::Graph {
        direction: Some(measured.data.direction.clone()),
        nodes: measured
            .data
            .nodes
            .iter()
            .map(|node| {
                let (label_width, label_height) = node.label_bbox.unwrap_or_default();
                ferrigura_tala::Node {
                    id: node.id.clone(),
                    parent_id: node.parent_id.clone(),
                    direction: node.dir.clone(),
                    is_group: node.is_group,
                    shape: node.shape.clone(),
                    width: node.width.unwrap_or_default(),
                    height: node.height.unwrap_or_default(),
                    label: node.label.clone(),
                    label_width,
                    label_height,
                }
            })
            .collect(),
        edges: measured
            .data
            .edges
            .iter()
            .map(|edge| ferrigura_tala::Edge {
                id: edge.id.clone(),
                source: edge.start.clone(),
                target: edge.end.clone(),
                source_arrow: !matches!(edge.arrow_type_start.as_str(), "" | "none"),
                target_arrow: !matches!(edge.arrow_type_end.as_str(), "" | "none"),
                label: edge.label.clone(),
                label_width: edge.width.unwrap_or_default(),
                label_height: edge.height.unwrap_or_default(),
            })
            .collect(),
    };
    if automatic || cycle(measured) {
        // Express the boxes in solver units so the native search sees smaller
        // clearances before it chooses a placement. Restore SVG units before
        // applying geometry. Only accept a complete, straight grid.
        let mut trial = measured.clone();
        if let Ok(layout) = ferrigura_tala::layout_compact_cycle(&mut graph)
            && layout.edges.len() == graph.edges.len()
            && matches!(
                super::pilot::apply_source_native(&mut trial, layout, config),
                Ok(true)
            )
        {
            *measured = trial;
            return Ok(true);
        }
        if automatic {
            return Ok(false);
        }
    }
    let layout = ferrigura_tala::layout_with_presentation(&graph)
        .map_err(|error| RenderError::Layout(error.to_string()))?;
    super::pilot::apply_source_native(measured, layout, config)
}

/// Prefer a straight TALA grid to a longer ELK drawing with bends.
///
/// # Errors
/// Returns the normal measurement, ELK or painting errors.
pub fn render_automatic(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<Animation>,
) -> Result<String, RenderError> {
    let config = Config::of(input);
    let mut elk = super::measure(input)?;
    let candidate = cycle(&elk).then(|| elk.clone());
    crate::unified::pipeline::lay_out_for_render(&mut elk, &config)?;
    if let Some(mut tala) = candidate
        && elk.data.edges.iter().any(|e| e.points.len() > 2)
        && matches!(solve(&mut tala, &config, true), Ok(true))
        && length(&tala) < length(&elk)
    {
        return super::paint_measured(input, &tala, &config, animation);
    }
    super::paint_measured(input, &elk, &config, animation)
}

fn length(graph: &Measured) -> f64 {
    graph
        .data
        .edges
        .iter()
        .flat_map(|e| e.points.windows(2))
        .map(|p| ferrigura_jsmath::hypot(p[0].x - p[1].x, p[0].y - p[1].y))
        .sum()
}

// Limit the additional solve to small cycles. Every node must participate
// in the feedback loop. A tree with one back edge does not qualify.
fn cycle(graph: &Measured) -> bool {
    let data = &graph.data;
    let n = data.nodes.len();
    if !(4..=8).contains(&n)
        || !(n..=n + 2).contains(&data.edges.len())
        || data
            .nodes
            .iter()
            .any(|node| node.is_group || node.shape != "squareRect")
        || data.edges.iter().any(|e| {
            e.start == e.end
                || !e.label.is_empty()
                || e.edge_type != "arrow_point"
                || e.thickness != "normal"
                || e.minlen.is_some_and(|len| len > 1)
        })
    {
        return false;
    }
    // A grid alternates colors like a chessboard. An odd cycle can
    // never connect only adjacent cells, so skip the solver in that case.
    [false, true].into_iter().all(|reverse| {
        let mut seen = vec![(&data.nodes[0].id, false)];
        let mut i = 0;
        while i < seen.len() {
            let (current, color) = seen[i];
            for edge in &data.edges {
                let (from, to) = if reverse {
                    (&edge.end, &edge.start)
                } else {
                    (&edge.start, &edge.end)
                };
                if from != current {
                    continue;
                }
                match seen.iter().find(|(node, _)| *node == to) {
                    Some((_, other)) if color == *other => return false,
                    Some(_) => {}
                    None => seen.push((to, !color)),
                }
            }
            i += 1;
        }
        seen.len() == n
    })
}
