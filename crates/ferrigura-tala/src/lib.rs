// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The Ferrigura port of D2's TALA engine.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

#[doc(hidden)]
pub const LICENSE_TEXT: &str = include_str!("../LICENSE");
#[doc(hidden)]
pub const GO_LICENSE_TEXT: &str = include_str!("../LICENSE-GO");
#[doc(hidden)]
pub const CSS_COLOR_PARSER_LICENSE_TEXT: &str = include_str!("../LICENSE-CSSCOLORPARSER");
#[doc(hidden)]
pub const SOURCE_NOTICE: &str = include_str!("../NOTICE.md");
#[doc(hidden)]
pub const SOURCE_REVISION: Option<&str> = option_env!("FERRIGURA_TALA_SOURCE_REVISION");

#[doc(hidden)]
pub mod balance;
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub mod compound;
#[cfg(test)]
mod connected;
mod context;
pub(crate) mod fast_hash;
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub mod flat;
#[doc(hidden)]
pub mod geometry;
mod go_rand;
mod go_sort;
mod graph_bounds;
#[cfg(test)]
#[path = "hierarchy/tests.rs"]
mod hierarchy_tests;
#[doc(hidden)]
pub mod initialize;
mod invariant;
mod label_geometry;
#[doc(hidden)]
pub mod labeling;
#[doc(hidden)]
pub mod layout_graph;
#[doc(hidden)]
pub mod limits;
#[doc(hidden)]
pub mod node_shape;
#[doc(hidden)]
pub mod normalize;
#[doc(hidden)]
pub mod ovg_seed;
mod placement;
#[cfg(any(test, feature = "oracle-probes"))]
mod placement_axes;
mod placement_cost;
mod positioned_routes;
#[doc(hidden)]
pub mod quality;
#[doc(hidden)]
pub mod route_output;
mod routing;
mod worker_pool;
pub use positioned_routes::{PositionedLayout, PositionedRoute, PositionedRouteLabel};
#[doc(hidden)]
pub use routing::first_positioned_rectangle_loop;
#[doc(hidden)]
pub mod seed_selection;
pub use seed_selection::{Options, PlanError, default_options};
#[doc(hidden)]
pub mod simplify;
#[doc(hidden)]
pub mod sizeless;
#[doc(hidden)]
pub mod source_engine;
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::optimizer_mutation_checkpoints;
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::source_graph_json_checkpoints;
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::{
    CenteredBranchScenario, centered_branch_checkpoints,
};
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::{
    SourceBranchSlotsScenario, source_branch_slots_checkpoints,
};
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::{
    SourceFlowScenario, SourceSymmetryScenario, source_flow_checkpoints,
    source_symmetry_checkpoints,
};
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::{
    SourceScoreSweepInput, source_score_sweep_checkpoint,
};
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::{
    SourceSizedMatrixInput, SourceSizedPassInput, source_sized_memo_matrix,
    source_sized_pass_checkpoint,
};
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::proof_exports::{
    SourceSizelessPassInput, source_sizeless_pass_checkpoint,
};
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use layout_graph::source_views::route_stage::source_shortcut_checkpoints;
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
    /// An internal invariant failed at a public entry point under panic unwinding.
    InternalInvariant(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedGraph => {
                formatter.write_str("TALA cannot lay out this measured graph")
            }
            Self::InvalidGraph => formatter.write_str("invalid measured graph for TALA"),
            Self::InvalidOptions(error) => fmt::Display::fmt(error, formatter),
            Self::WorkLimit => formatter.write_str("TALA input exceeds its work limit"),
            Self::Cancelled => formatter.write_str("TALA layout cancelled"),
            Self::InternalInvariant(operation) => {
                write!(
                    formatter,
                    "TALA {operation} failed due to an internal invariant"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    fn from_cancellation(_: context::Cancelled) -> Self {
        Self::Cancelled
    }
}

// Legacy operation probes have an independent, smaller inspection limit.
const MAX_NODES: usize = 32;
const MAX_EDGES: usize = 32;

fn valid_dimension(value: f64) -> bool {
    (0.0..=4_096.0).contains(&value)
}

/// Lays out a measured graph with TALA's default seed plan.
///
/// # Errors
/// Returns an error for invalid or unsupported input or exhausted layout work.
pub fn layout(graph: &Graph) -> Result<Layout, Error> {
    layout_with_presentation(graph).map(source_engine::SourceLayout::into_geometry)
}

/// Lays out a measured graph and retains the curve controls used by the renderer.
#[doc(hidden)]
pub fn layout_with_presentation(graph: &Graph) -> Result<source_engine::SourceLayout, Error> {
    recover_source_invariant("layout", || {
        source_engine::layout_measured(graph, &seed_selection::LayoutRun::with_defaults())
    })
}

/// Lays out a measured graph with the top-left corners of the nodes in `pins`, by node id, fixed
/// where they are given: absolute for a node outside every group, relative to its group for a
/// node inside one, as D2 reads `top` and `left`. A pin naming no node is ignored.
///
/// # Errors
/// Returns an error for invalid or unsupported input or exhausted layout work.
pub fn layout_pinned(graph: &Graph, pins: &HashMap<String, Point>) -> Result<Layout, Error> {
    layout_pinned_with_presentation(graph, pins).map(source_engine::SourceLayout::into_geometry)
}

/// [`layout_pinned`] that retains the curve controls used by the renderer.
#[doc(hidden)]
pub fn layout_pinned_with_presentation(
    graph: &Graph,
    pins: &HashMap<String, Point>,
) -> Result<source_engine::SourceLayout, Error> {
    recover_source_invariant("layout", || {
        source_engine::layout_measured_pinned(
            graph,
            &seed_selection::LayoutRun::with_defaults(),
            pins,
        )
    })
}

/// A tighter search profile for small cycles of unlabeled links between
/// rectangles. Scale input dimensions rather than shrinking the final drawing.
/// The reference entry points retain the original coordinate system.
#[doc(hidden)]
pub fn layout_compact_cycle(graph: &mut Graph) -> Result<source_engine::SourceLayout, Error> {
    const SCALE: f64 = 1.75;
    if !(4..=8).contains(&graph.nodes.len())
        || graph.edges.len() > 10
        || graph
            .nodes
            .iter()
            .any(|n| n.is_group || n.shape != "squareRect")
        || graph.edges.iter().any(|e| !e.label.is_empty())
    {
        return Err(Error::UnsupportedGraph);
    }
    let original: Vec<_> = graph.nodes.iter().map(|n| (n.width, n.height)).collect();
    for node in &mut graph.nodes {
        node.width *= SCALE;
        node.height *= SCALE;
    }
    let result = layout_with_presentation(graph);
    for (node, (width, height)) in graph.nodes.iter_mut().zip(original) {
        node.width = width;
        node.height = height;
    }
    let mut layout = result?;
    for node in &mut layout.nodes {
        let g = &mut node.geometry;
        g.x /= SCALE;
        g.y /= SCALE;
        g.width /= SCALE;
        g.height /= SCALE;
        if !graph
            .nodes
            .iter()
            .any(|n| n.id == g.id && n.width == g.width && n.height == g.height)
        {
            return Err(Error::UnsupportedGraph);
        }
    }
    for edge in &mut layout.edges {
        for p in &mut edge.geometry.points {
            p.x /= SCALE;
            p.y /= SCALE;
        }
    }
    Ok(layout)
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
    recover_source_invariant("layout", || {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let plan = seed_selection::SeedPlan::from_options(graph_seeds, options)
            .map_err(Error::InvalidOptions)?;
        let run = seed_selection::LayoutRun {
            plan,
            cancelled: &cancelled,
        };
        let result = source_engine::layout_measured(graph, &run)
            .map(source_engine::SourceLayout::into_geometry);
        if cancelled() {
            return Err(Error::Cancelled);
        }
        result
    })
}

/// Reroutes selected connectors in their existing absolute
/// coordinates. Each selection must borrow an edge from `graph.edges`.
/// Existing routes and saved captions reserve space while new routes are found.
///
/// # Errors
/// Returns an error for invalid selections, incomplete positioned geometry,
/// unsupported routing topology, exhausted work, or cancellation. The complete
/// patch is prepared before any selected edge is updated.
pub fn route_edges(
    graph: &Graph,
    layout: &mut PositionedLayout,
    requested: &[&Edge],
    cancellation: limits::Cancellation<'_>,
) -> Result<(), Error> {
    recover_source_invariant("edge routing", || {
        positioned_routes::route_edges(graph, layout, requested, cancellation)
    })
}

// Only unwinding builds can recover a panic. This boundary never formats the
// payload or replaces the application's panic hook.
fn recover_source_invariant<T>(
    operation: &'static str,
    work: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .map_err(|_| Error::InternalInvariant(operation))?
}

#[cfg(all(test, panic = "unwind"))]
mod invariant_tests;
#[cfg(test)]
mod options_tests;
