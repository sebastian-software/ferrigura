//! Adapts Ferrigura's measured flowchart data to the TALA engine.

use std::collections::{BTreeMap, HashMap};

use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::value::Value;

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
    render_with_tala_overrides(input, animation, &|_| false)
}

/// Carries explicit theme variables through the layout and paint steps.
///
/// # Errors
///
/// Returns the errors of [`render_with_tala`].
pub fn render_with_tala_overrides(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<Animation>,
    overridden: &dyn Fn(&str) -> bool,
) -> Result<String, RenderError> {
    let config = Config::of(input);
    let mut measured = super::measure(input, false)?;
    lay_out(&mut measured, &config)?;
    super::paint_measured(input, &measured, &config, animation, overridden)
}

/// Draws a flowchart with TALA, or returns `None` when TALA declines its measured graph: exhausted
/// layout work, such as more nodes than TALA lays out, or a graph TALA reports it cannot lay out.
/// The caller then lays it out with another engine. Other layout failures, such as a broken invariant, stay errors.
///
/// # Errors
///
/// Returns the measurement and painting errors of [`render_with_tala`], and its layout errors
/// other than the ones that return `None`.
pub fn render_with_tala_if_supported(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<Animation>,
    overridden: &dyn Fn(&str) -> bool,
) -> Result<Option<String>, RenderError> {
    let config = Config::of(input);
    let mut measured = super::measure(input, false)?;
    match solve(&mut measured, &config, false) {
        Ok(_) => super::paint_measured(input, &measured, &config, animation, overridden).map(Some),
        Err(Failure::Declined(_)) => Ok(None),
        Err(failure) => Err(failure.into()),
    }
}

pub(super) fn lay_out(measured: &mut Measured, config: &Config<'_>) -> Result<bool, RenderError> {
    solve(measured, config, false).map_err(RenderError::from)
}

/// Why TALA did not lay out a measured graph.
enum Failure {
    /// TALA does not lay out this graph: exhausted work, or a graph it reports it cannot lay out.
    Declined(ferrigura_tala::Error),
    /// Any other failure, such as an invalid graph, a broken invariant or geometry that does not
    /// fit the measured graph.
    Failed(RenderError),
}

impl From<Failure> for RenderError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Declined(error) => Self::Layout(error.to_string()),
            Failure::Failed(error) => error,
        }
    }
}

fn solve(measured: &mut Measured, config: &Config<'_>, automatic: bool) -> Result<bool, Failure> {
    let mut graph = graph_of(measured);
    let pins = pins(measured, config);
    if !pins.is_empty() {
        // A pinned node stays where it is pinned: the folds and the compact cycle, which move or
        // scale the nodes, do not apply, and the automatic choice keeps ELK, which places no pins.
        if automatic {
            return Ok(false);
        }
        let layout =
            ferrigura_tala::layout_pinned_with_presentation(&graph, &pins).map_err(failure_of)?;
        return super::pilot::apply_source_pinned(measured, layout, config)
            .map_err(Failure::Failed);
    }
    if super::policy::reading_axis(&measured.data) {
        let routed = fold(measured, &graph);
        if routed || automatic {
            return Ok(routed);
        }
    }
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
    let layout = ferrigura_tala::layout_with_presentation(&graph).map_err(failure_of)?;
    super::pilot::apply_source_native(measured, layout, config).map_err(Failure::Failed)
}

fn failure_of(error: ferrigura_tala::Error) -> Failure {
    match error {
        ferrigura_tala::Error::UnsupportedGraph | ferrigura_tala::Error::WorkLimit => {
            Failure::Declined(error)
        }
        _ => Failure::Failed(RenderError::Layout(error.to_string())),
    }
}

/// Prefer a compact TALA grid to a longer ELK drawing with bends.
///
/// # Errors
/// Returns the normal measurement, ELK or painting errors.
pub fn render_automatic(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<Animation>,
) -> Result<String, RenderError> {
    render_automatic_with_overrides(input, animation, &|_| false)
}

/// Carries explicit theme variables through the layout and paint steps.
///
/// # Errors
///
/// Returns the errors of [`render_automatic`].
pub fn render_automatic_with_overrides(
    input: &Context<'_, FlowchartDiagram, Section<'_>>,
    animation: Option<Animation>,
    overridden: &dyn Fn(&str) -> bool,
) -> Result<String, RenderError> {
    let config = Config::of(input);
    let mut elk = super::measure(input, true)?;
    // A diagram with connectors stays with ELK, which draws them. The small cycles TALA may take
    // are too small for automatic ones.
    if super::connectors::drawn(&config)
        && (!super::connectors::marked(&elk.data).is_empty()
            || (super::connectors::automatic(&config) && !cycle(&elk)))
    {
        let elk = super::lay_out_with_connectors(input, &config)?;
        return super::paint_measured(input, &elk, &config, animation, overridden);
    }
    // TALA lays out the edges each on its own.
    let candidate = if !cycle(&elk) {
        None
    } else if elk.data.merge_edges {
        Some(super::measure(input, false)?)
    } else {
        Some(elk.clone())
    };
    crate::unified::pipeline::lay_out_for_render(&mut elk, &config)?;
    if let Some(mut tala) = candidate
        && elk.data.edges.iter().any(|e| e.points.len() > 2)
        && matches!(solve(&mut tala, &config, true), Ok(true))
        && length(&tala) < length(&elk)
    {
        return super::paint_measured(input, &tala, &config, animation, overridden);
    }
    super::paint_measured(input, &elk, &config, animation, overridden)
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
        || !super::policy::plain_links(data)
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

/// The pinned top-left corners of the nodes (Mermaid 13, D784), by node id: a node's own `x` and
/// `y` from its shape data, else its entry in `tala.pins`. A pin of a group or of an id that is no
/// node, and an entry whose `x` or `y` is not an integer of at most 1e9 either way, pin nothing.
fn pins(measured: &Measured, config: &Config<'_>) -> HashMap<String, ferrigura_tala::Point> {
    let point = |entry: &BTreeMap<String, Value>| {
        let coordinate = |key| {
            entry
                .get(key)
                .and_then(Value::as_f64)
                .filter(|value| value.fract() == 0.0 && value.abs() <= 1e9)
        };
        Some(ferrigura_tala::Point {
            x: coordinate("x")?,
            y: coordinate("y")?,
        })
    };
    let configured = config.section.tala.and_then(|tala| tala.pins.as_ref());
    measured
        .data
        .nodes
        .iter()
        .filter(|node| !node.is_group)
        .filter_map(|node| {
            let pin = point(&node.metadata).or_else(|| {
                configured
                    .and_then(|pins| pins.get(&node.id))
                    .and_then(Value::as_object)
                    .and_then(point)
            })?;
            Some((node.id.clone(), pin))
        })
        .collect()
}

pub(super) fn graph_of(measured: &Measured) -> ferrigura_tala::Graph {
    ferrigura_tala::Graph {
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
                    direction: super::pilot::tala_direction(&measured.data, node),
                    is_group: node.is_group,
                    shape: super::pilot::tala_shape(node),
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
    }
}

/// Keep the first half on the reading axis and fold the remaining steps
/// back toward the entry. TALA selects the ports and routes the returns.
fn fold(measured: &mut Measured, graph: &ferrigura_tala::Graph) -> bool {
    let sideways = matches!(measured.data.direction.as_str(), "LR" | "RL");
    let reverse = matches!(measured.data.direction.as_str(), "RL" | "BT");
    let span = graph.nodes.len() / 2;
    let width = graph.nodes.iter().map(|n| n.width).fold(0., f64::max);
    let height = graph.nodes.iter().map(|n| n.height).fold(0., f64::max);
    let spacing = crate::style::ROOT_SPACING;
    let channel = 2. * crate::style::LAYER_TURN_SPACING;
    let mut layout = ferrigura_tala::PositionedLayout {
        nodes: graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                let row = usize::from(i >= span);
                let col = if reverse != (row == 1) {
                    span - 1 - i % span
                } else {
                    i % span
                };
                let (x, y) = if sideways {
                    (
                        col as f64 * (width + spacing),
                        row as f64 * (height + channel),
                    )
                } else {
                    (
                        row as f64 * (width + channel),
                        col as f64 * (height + spacing),
                    )
                };
                ferrigura_tala::NodeGeometry {
                    id: node.id.clone(),
                    width: node.width,
                    height: node.height,
                    x: x + (width - node.width) / 2.,
                    y: y + (height - node.height) / 2.,
                }
            })
            .collect(),
        edges: graph
            .edges
            .iter()
            .map(|e| ferrigura_tala::PositionedRoute {
                id: e.id.clone(),
                points: Vec::new(),
                is_curve: false,
                label: None,
            })
            .collect(),
    };
    if ferrigura_tala::route_edges(
        graph,
        &mut layout,
        &graph.edges.iter().collect::<Vec<_>>(),
        ferrigura_tala::limits::Cancellation::None,
    )
    .is_err()
    {
        return false;
    }
    if layout.edges.iter().zip(&graph.edges).any(|(route, e)| {
        let feedback = e.target == graph.nodes[0].id && e.source != graph.nodes[2 * span - 1].id;
        route.is_curve || route.points.len() != if feedback { 4 } else { 2 }
    }) {
        return false;
    }
    for (node, g) in measured.data.nodes.iter_mut().zip(layout.nodes) {
        node.x = Some(g.x + g.width / 2.);
        node.y = Some(g.y + g.height / 2.);
    }
    for (edge, g) in measured.data.edges.iter_mut().zip(layout.edges) {
        edge.curve = Some("rounded".to_owned());
        edge.points = g
            .points
            .into_iter()
            .map(|p| crate::unified::geom::Point::new(p.x, p.y))
            .collect();
    }
    true
}
