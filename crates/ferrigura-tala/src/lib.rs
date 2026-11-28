// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The experimental Ferrigura port of D2's TALA engine.

use std::fmt;

use serde::{Deserialize, Serialize};

#[doc(hidden)]
pub const LICENSE_TEXT: &str = include_str!("../LICENSE");
#[doc(hidden)]
pub const GO_LICENSE_TEXT: &str = include_str!("../LICENSE-GO");
#[doc(hidden)]
pub const SOURCE_NOTICE: &str = include_str!("../NOTICE.md");
#[doc(hidden)]
pub const SOURCE_REVISION: Option<&str> = option_env!("FERRIGURA_TALA_SOURCE_REVISION");

#[doc(hidden)]
pub mod balance;
#[doc(hidden)]
pub mod compound;
mod connected;
#[doc(hidden)]
pub mod flat;
mod go_rand;
mod hierarchy;
#[doc(hidden)]
pub mod initialize;
#[doc(hidden)]
pub mod labeling;
#[doc(hidden)]
pub mod layout_graph;
#[doc(hidden)]
pub mod limits;
#[doc(hidden)]
pub mod normalize;
#[doc(hidden)]
pub mod ovg_seed;
mod placement;
mod placement_axes;
mod positioned_routes;
#[doc(hidden)]
pub mod quality;
#[doc(hidden)]
pub mod route_output;
mod routing;
pub use positioned_routes::{PositionedLayout, PositionedRoute, PositionedRouteLabel, route_edges};
#[doc(hidden)]
pub mod seed_selection;
pub use seed_selection::{Options, PlanError, default_options};
#[doc(hidden)]
pub mod simplify;
#[doc(hidden)]
pub mod sizeless;
#[doc(hidden)]
pub mod stress_initialize;

/// Input measured by the renderer. Positions in the output share one absolute coordinate system.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub direction: Option<String>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub parent_id: Option<String>,
    pub direction: Option<String>,
    pub is_group: bool,
    pub shape: String,
    pub width: f64,
    pub height: f64,
    pub label: String,
    pub label_width: f64,
    pub label_height: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub source_arrow: bool,
    pub target_arrow: bool,
    pub label: String,
    pub label_width: f64,
    pub label_height: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct NodeGeometry {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct EdgeGeometry {
    pub id: String,
    pub points: Vec<Point>,
    pub label: Option<Point>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct Layout {
    pub nodes: Vec<NodeGeometry>,
    pub edges: Vec<EdgeGeometry>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Error {
    UnsupportedGraph,
    InvalidGraph,
    InvalidOptions(PlanError),
    WorkLimit,
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedGraph => formatter.write_str(
                "this graph is outside the experimental TALA port; select ELK for this diagram",
            ),
            Self::InvalidGraph => formatter.write_str("invalid measured graph for TALA"),
            Self::InvalidOptions(error) => fmt::Display::fmt(error, formatter),
            Self::WorkLimit => {
                formatter.write_str("experimental TALA input exceeds its work limit")
            }
            Self::Cancelled => formatter.write_str("TALA layout cancelled"),
        }
    }
}

impl std::error::Error for Error {}

// This limit keeps each graph admitted by this experimental stage small. Broader topology
// will need its own solver work counters rather than increasing these limits alone.
const MAX_NODES: usize = 32;
const MAX_EDGES: usize = 32;

fn valid_direction(direction: Option<&str>) -> bool {
    matches!(
        direction,
        None | Some("" | "TB" | "TD" | "BT" | "LR" | "RL")
    )
}

fn valid_dimension(value: f64) -> bool {
    (0.0..=4_096.0).contains(&value)
}

/// Runs the native layout covered by this build's differential corpus.
///
/// # Errors
/// Returns an error for invalid measurement, graphs over the pilot work limit, and topology
/// whose placement or routing has not yet been ported.
pub fn layout(graph: &Graph) -> Result<Layout, Error> {
    layout_measured(graph, &seed_selection::LayoutRun::with_defaults())
}

/// Lays out a measured graph with explicit solver options.
///
/// The graph's `tala-seeds` data, when supplied, takes precedence over caller
/// seeds. Its entries can be signed integers or their decimal string form.
///
/// # Errors
/// Returns cancellation, an invalid option or graph, exhausted work, or an
/// unsupported placement or routing mode.
pub fn layout_with_options(
    graph: &Graph,
    graph_seeds: Option<&serde_json::Value>,
    options: &Options,
    cancelled: impl Fn() -> bool + Sync,
) -> Result<Layout, Error> {
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let plan = seed_selection::SeedPlan::from_options(graph_seeds, options)
        .map_err(Error::InvalidOptions)?;
    let run = seed_selection::LayoutRun {
        plan,
        cancelled: &cancelled,
    };
    let result = layout_measured(graph, &run);
    if cancelled() {
        return Err(Error::Cancelled);
    }
    result
}

fn layout_measured(graph: &Graph, run: &seed_selection::LayoutRun<'_>) -> Result<Layout, Error> {
    if graph.nodes.len() > MAX_NODES || graph.edges.len() > MAX_EDGES {
        return Err(Error::WorkLimit);
    }

    if !valid_direction(graph.direction.as_deref()) {
        return Err(Error::InvalidGraph);
    }

    if graph.nodes.iter().any(|node| {
        !valid_direction(node.direction.as_deref())
            || ![node.width, node.height, node.label_width, node.label_height]
                .into_iter()
                .all(valid_dimension)
    }) || graph
        .edges
        .iter()
        .any(|edge| !valid_dimension(edge.label_width) || !valid_dimension(edge.label_height))
    {
        return Err(Error::InvalidGraph);
    }
    let cancel = || (run.cancelled)().then_some(limits::CancelReason::Cancelled);
    let translated = layout_graph::LayoutGraph::translate_with_cancellation(
        graph,
        limits::Cancellation::Poll(&cancel),
    )?;
    let shaped = translated
        .nodes
        .iter()
        .any(|node| node.shape != layout_graph::Shape::Square);
    if graph
        .nodes
        .iter()
        .any(|node| node.is_group || node.parent_id.is_some())
    {
        let layout = if !shaped && let Some(layout) = hierarchy::layout(graph, &translated) {
            layout
        } else {
            compound::production_layout(graph, translated, run)?
        };
        check_bounds(&layout.nodes)?;
        return Ok(layout);
    }

    if shaped {
        if let ([node], [edge]) = (graph.nodes.as_slice(), graph.edges.as_slice())
            && !node.is_group
            && node.parent_id.is_none()
        {
            let mut body = NodeGeometry {
                id: node.id.clone(),
                x: 0.0,
                y: 0.0,
                width: node.width,
                height: node.height,
            };
            let route =
                routing::isolated_shaped_loop(translated.nodes[0].shape.into(), &mut body, edge)?;
            return Ok(Layout {
                nodes: vec![body],
                edges: vec![route],
            });
        }
        let layout = flat::production_layout(graph, translated, run)?;
        check_bounds(&layout.nodes)?;
        return Ok(layout);
    }

    if let [node] = graph.nodes.as_slice()
        && !graph.edges.is_empty()
    {
        let mut geometry = NodeGeometry {
            id: node.id.clone(),
            x: 0.0,
            y: 0.0,
            width: node.width,
            height: node.height,
        };
        let edges = match graph.edges.as_slice() {
            [edge] => vec![routing::isolated_rectangle_loop(&mut geometry, edge)?],
            edges => routing::isolated_rectangle_loops(&mut geometry, edges, &translated)?,
        };
        return Ok(Layout {
            nodes: vec![geometry],
            edges,
        });
    }
    if !graph.edges.is_empty() {
        if let Some(layout) = connected::layout(graph) {
            return Ok(layout);
        }
        let layout = flat::production_layout(graph, translated, run)?;
        check_bounds(&layout.nodes)?;
        return Ok(layout);
    }
    let nodes = placement::place(graph).ok_or(Error::UnsupportedGraph)?;
    check_bounds(&nodes)?;
    Ok(Layout {
        nodes,
        edges: Vec::new(),
    })
}

fn check_bounds(nodes: &[NodeGeometry]) -> Result<(), Error> {
    if nodes
        .iter()
        .any(|node| node.x + node.width > 30_000.0 || node.y + node.height > 30_000.0)
    {
        return Err(Error::WorkLimit);
    }
    Ok(())
}

#[cfg(test)]
mod options_tests;
