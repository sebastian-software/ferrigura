// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_label_boxes.go.

use crate::fast_hash::FastHashMap;
use crate::layout_graph::geometry::{Bounds, segment_intersects_box};
use crate::ovg_seed::{RouteScan, point_key};
use crate::{Error, Point};

use super::{GraphArena, SourceOvg, ViewId, WeightedState};

#[derive(Clone, Copy)]
struct LabelHitSpan {
    start: usize,
    end: usize,
}

pub(super) struct NodeLabelBoxes {
    nodes: Vec<(usize, Bounds)>,
    spans: Vec<Option<LabelHitSpan>>,
    hits: Vec<usize>,
    detached: FastHashMap<[(u64, u64); 2], Vec<usize>>,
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
        Ok(Self::from_boxes(nodes, edge_count))
    }

    fn from_boxes(nodes: Vec<(usize, Bounds)>, edge_count: usize) -> Self {
        Self {
            nodes,
            spans: vec![None; edge_count],
            hits: Vec::new(),
            detached: FastHashMap::default(),
        }
    }

    pub(super) fn hits(&mut self, link: Option<usize>, points: [Point; 2]) -> &[usize] {
        let [start, end] = points;
        let nodes = &self.nodes;
        let query = || {
            nodes.iter().filter_map(move |&(node, bounds)| {
                segment_intersects_box(Some(start), Some(end), Some(bounds)).then_some(node)
            })
        };
        if let Some(link) = link {
            let span = self.spans[link].get_or_insert_with(|| {
                let start = self.hits.len();
                self.hits.extend(query());
                LabelHitSpan {
                    start,
                    end: self.hits.len(),
                }
            });
            &self.hits[span.start..span.end]
        } else {
            // Detached links have no arena slot. Their fixed endpoints are
            // sufficient to identify the query against this immutable index.
            self.detached
                .entry(points.map(point_key))
                .or_insert_with(|| query().collect())
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct PinnedHit {
        round: usize,
        slot: usize,
        hits: Vec<usize>,
    }

    #[test]
    fn source_route_label_box_hits_match_scan_for_indexed_and_detached_links() {
        let expected: Vec<PinnedHit> =
            serde_json::from_str(include_str!("label-box-hits.json")).unwrap();
        let point = |x, y| Point { x, y };
        let links = (0..10)
            .flat_map(|index| {
                let axis = f64::from(index) * 10.0;
                [
                    [point(-5.0, axis), point(105.0, axis)],
                    [point(axis, -5.0), point(axis, 105.0)],
                ]
            })
            .collect::<Vec<_>>();
        let detached = [point(0.0, 0.0), point(100.0, 100.0)];
        let nodes = (0..7_u32)
            .map(|node| {
                let x = f64::from(node) * 13.0;
                let y = f64::from(node) * 9.0;
                (node as usize, [[x, x + 12.0], [y, y + 7.0]])
            })
            .collect::<Vec<_>>();
        let mut index = NodeLabelBoxes::from_boxes(nodes.clone(), links.len());
        let mut count = 0;
        let mut initial_pool_len = 0;
        for round in 0..2 {
            for (slot, points) in links.iter().copied().chain([detached]).enumerate() {
                let [start, end] = points;
                let scan = nodes
                    .iter()
                    .filter_map(|&(node, bounds)| {
                        segment_intersects_box(Some(start), Some(end), Some(bounds)).then_some(node)
                    })
                    .collect::<Vec<_>>();
                let pinned = &expected[count];
                let slot_in_ovg = (slot < links.len()).then_some(slot);
                assert_eq!((pinned.round, pinned.slot), (round, slot));
                assert_eq!(pinned.hits, scan);
                assert_eq!(index.hits(slot_in_ovg, points), scan);
                count += 1;
            }
            assert!(index.spans.iter().all(Option::is_some));
            assert_eq!(index.detached.len(), 1);
            if round == 0 {
                initial_pool_len = index.hits.len();
            } else {
                assert_eq!(index.hits.len(), initial_pool_len);
            }
        }
        assert_eq!(count, expected.len());
    }
}
