// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_label_boxes.go.

use crate::layout_graph::geometry::{Bounds, segment_intersects_box};
use crate::ovg_seed::RouteScan;
use crate::{Error, Point};

use super::{GraphArena, SourceOvg, ViewId, WeightedState};

pub(super) struct NodeLabelBoxes {
    nodes: Vec<(usize, Bounds)>,
    hits: Vec<Option<Vec<usize>>>,
}

impl NodeLabelBoxes {
    fn new(arena: &GraphArena, view: ViewId, edge_count: usize) -> Result<Self, Error> {
        let nodes = arena
            .view(view)
            .nodes
            .iter()
            .filter_map(|&node| {
                let label = arena.ordered_graph.nodes[node].label.as_ref()?;
                if label.text.is_empty() {
                    return None;
                }
                Some(arena.source_label_host(node).map(|host| {
                    let position = arena.label_position(node).unwrap_or_default();
                    let body = host.caption_box(position, [label.width, label.height]);
                    (node, [[body.x, body.right()], [body.y, body.bottom()]])
                }))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            nodes,
            hits: std::iter::repeat_with(|| None).take(edge_count).collect(),
        })
    }

    pub(super) fn hits(&mut self, link: usize, [start, end]: [Point; 2]) -> &[usize] {
        self.hits[link].get_or_insert_with(|| {
            self.nodes
                .iter()
                .filter_map(|&(node, bounds)| {
                    segment_intersects_box(Some(start), Some(end), Some(bounds)).then_some(node)
                })
                .collect()
        })
    }
}

impl WeightedState {
    pub(in crate::layout_graph::source_views::route_stage) fn prepare_source_node_labels(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        ovg: &SourceOvg,
        edge: usize,
        work: &mut impl RouteScan,
    ) -> Result<usize, Error> {
        if self.node_labels.is_none() {
            self.node_labels = Some(NodeLabelBoxes::new(arena, view, ovg.edges.len())?);
        }
        let edge = &arena.ordered_graph.edges[edge];
        let mut count = 0;
        for &node in &arena.view(view).nodes {
            work.step()?;
            if node != edge.from
                && node != edge.to
                && arena.ordered_graph.nodes[node]
                    .label
                    .as_ref()
                    .is_some_and(|label| !label.text.is_empty())
            {
                count += 1;
            }
        }
        Ok(count)
    }
}
