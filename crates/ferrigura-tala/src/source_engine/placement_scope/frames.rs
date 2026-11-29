// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 b463ea5, internal/placement/{node_placement,sized_optimizer}.go
// and internal/placementcost/edge_length.go.

use std::collections::HashMap;

use super::PreparedPlacementScope;
use crate::layout_graph::source_views::{GraphArena, SourceEdgeAbduction, ViewId};
use crate::sizeless::{FrameAbduction, FrameDescendant, FrameScoring, RelativeBody};
use crate::{Error, Point};

pub(super) struct FrameGeometry {
    descendants: Vec<FrameDescendant>,
    abductions: Vec<FrameAbduction>,
}

impl FrameGeometry {
    pub(super) fn scoring<'a>(&'a self, frame_ids: &'a [i64]) -> FrameScoring<'a> {
        FrameScoring {
            ids: frame_ids,
            abductions: &self.abductions,
            descendants: &self.descendants,
        }
    }
}

impl PreparedPlacementScope {
    /// Binds the actual initialized descendants and replaced endpoints.
    /// Geometry is relative to its movable frame, while topology stays in
    /// authored sibling and edge order.
    pub(crate) fn bind_frames(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        abductions: &[SourceEdgeAbduction],
    ) -> Result<(), Error> {
        let graph = arena.view(view);
        let mut relative = HashMap::new();
        let mut order = Vec::new();
        for (owner, &frame) in graph.nodes.iter().enumerate() {
            let descendants = arena.all_descendants(view, Some(frame), true);
            if descendants.is_empty() {
                continue;
            }
            let origin = arena.node_state[frame]
                .top_left
                .ok_or(Error::InvalidGraph)?;
            for slot in descendants {
                if self.by_slot[slot].is_some() {
                    return Err(Error::InvalidGraph);
                }
                let body = &arena.ordered_graph.nodes[slot];
                let at = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
                let geometry = RelativeBody {
                    id: body.id,
                    position: Point {
                        x: at.x - origin.x,
                        y: at.y - origin.y,
                    },
                    width: body.width,
                    height: body.height,
                };
                if relative.insert(slot, (owner, geometry)).is_some() {
                    return Err(Error::InvalidGraph);
                }
                order.push(slot);
            }
        }

        self.bind_clusters(arena, view, &relative)?;
        let descendants = order
            .into_iter()
            .filter(|slot| {
                let owner = relative[slot].0;
                !arena.node_state[graph.nodes[owner]].is_cluster_vessel
            })
            .map(|slot| {
                let (owner, body) = relative[&slot];
                let parent = arena.ancestry_parent(slot).ok_or(Error::InvalidGraph)?;
                if self.by_slot[parent] != Some(owner)
                    && !relative
                        .get(&parent)
                        .is_some_and(|(frame, _)| *frame == owner)
                {
                    return Err(Error::InvalidGraph);
                }
                let neighbors = arena.ordered_graph.nodes[slot]
                    .incident_edges
                    .iter()
                    .filter_map(|&edge| {
                        let edge = &arena.ordered_graph.edges[edge];
                        let peer = if edge.from == slot {
                            edge.to
                        } else {
                            edge.from
                        };
                        relative
                            .get(&peer)
                            .filter(|(frame, _)| *frame == owner)
                            .map(|(_, body)| body.id)
                    })
                    .collect();
                Ok(FrameDescendant {
                    owner,
                    parent: arena.ordered_graph.nodes[parent].id,
                    body,
                    neighbors,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;

        let edges = graph
            .edges
            .iter()
            .enumerate()
            .map(|(index, &slot)| (slot, index))
            .collect::<HashMap<_, _>>();
        let mut replacements = Vec::new();
        for edge in abductions {
            let Some(&index) = edges.get(&edge.edge) else {
                continue;
            };
            let linked = self.clusters.get(index).copied().flatten();
            let (Some(from_slot), Some(to_slot)) = (edge.current_from, edge.current_to) else {
                continue;
            };
            let from = self.by_slot[from_slot].ok_or(Error::InvalidGraph)?;
            let to = self.by_slot[to_slot].ok_or(Error::InvalidGraph)?;
            let bound = |slot: Option<usize>, owner| {
                slot.map(|slot| {
                    relative
                        .get(&slot)
                        .filter(|(frame, _)| *frame == owner)
                        .map(|(_, body)| *body)
                        .ok_or(Error::InvalidGraph)
                })
                .transpose()
            };
            let original_from = if linked.is_some_and(|link| link.vessel == from) {
                None
            } else {
                bound(edge.original_from, from)?
            };
            let original_to = if linked.is_some_and(|link| link.vessel == to) {
                None
            } else {
                bound(edge.original_to, to)?
            };
            if original_from.is_some() || original_to.is_some() {
                replacements.push(FrameAbduction {
                    from,
                    to,
                    original_from,
                    original_to,
                });
            }
        }
        self.frames =
            (!descendants.is_empty() || !replacements.is_empty()).then_some(FrameGeometry {
                descendants,
                abductions: replacements,
            });
        Ok(())
    }
}
