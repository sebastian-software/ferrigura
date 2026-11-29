// SPDX-License-Identifier: MPL-2.0
// Live-Go checkpoint of measured graph spacing after Prepare.

use serde::Deserialize;

use crate::Error;
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::node_shape::D2ShapeKind;
use crate::source_engine::preprocess;

mod fit;
pub use fit::{FitGraphScenario, fit_graph_checkpoints};

/// Measured bodies and authored decoration metadata before source Prepare.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerPaddingScenario {
    graph: LayoutGraph,
    decorations: Vec<NodeDecoration>,
    queries: Vec<Option<usize>>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[derive(Default)]
struct NodeDecoration {
    shape: Option<String>,
    label_position: Option<i8>,
    icon_position: Option<i8>,
    is_container: Option<bool>,
    nears: Vec<usize>,
}

/// Captures each query's insets without and with direct child spacing.
/// # Errors
/// Rejects invalid fixture node references and unsupported source shape names.
pub fn container_padding_checkpoints(
    input: Vec<ContainerPaddingScenario>,
) -> Result<Vec<Vec<[[f64; 4]; 2]>>, Error> {
    input
        .into_iter()
        .map(ContainerPaddingScenario::run)
        .collect()
}

impl ContainerPaddingScenario {
    fn run(self) -> Result<Vec<[[f64; 4]; 2]>, Error> {
        let (mut arena, queries) = self.into_measured()?;
        let view = arena.root();
        preprocess::apply_to_view(&mut arena, view)?;
        Ok(queries
            .into_iter()
            .map(|slot| [false, true].map(|children| arena.container_padding(view, slot, children)))
            .collect())
    }

    pub(super) fn into_measured(self) -> Result<(GraphArena, Vec<Option<usize>>), Error> {
        let count = self.graph.nodes.len();
        if self.decorations.len() != count
            || self.queries.iter().flatten().any(|&slot| slot >= count)
            || self
                .decorations
                .iter()
                .any(|node| node.nears.iter().any(|&slot| slot >= count))
            || self.graph.roots.iter().any(|&slot| slot >= count)
            || self
                .graph
                .edges
                .iter()
                .any(|edge| edge.from >= count || edge.to >= count)
            || self.graph.nodes.iter().any(|node| {
                node.parent.is_some_and(|slot| slot >= count)
                    || node.children.iter().any(|&slot| slot >= count)
                    || node
                        .incident_edges
                        .iter()
                        .any(|&slot| slot >= self.graph.edges.len())
            })
        {
            return Err(Error::InvalidGraph);
        }

        let mut arena = GraphArena::from_layout_graph(self.graph);
        for (slot, decoration) in self.decorations.into_iter().enumerate() {
            let state = &mut arena.node_state[slot];
            if let Some(shape) = decoration.shape {
                state.source_shape =
                    Some(D2ShapeKind::from_type_name(&shape).ok_or(Error::InvalidGraph)?);
            }
            if let Some(container) = decoration.is_container {
                state.is_container = container;
            }
            state.nears.extend(decoration.nears);
            arena.set_decoration_positions(
                slot,
                decoration.label_position,
                decoration.icon_position,
            );
        }
        Ok((arena, self.queries))
    }
}
