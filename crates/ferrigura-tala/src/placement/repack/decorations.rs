// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/score.go.

use crate::flat::body_box;
use crate::geometry::Box;
use crate::label_geometry::CaptionPosition;
use crate::layout_graph::{LayoutGraph, LayoutNode, Shape, geometry::boxes_overlap};
use crate::limits::{WorkError, WorkGuard};
use crate::node_shape::PortShape;
use crate::{Error, NodeGeometry};

use crate::layout_graph::bounds::painted_outside_icon_size;

pub(super) struct DecorationFrame<'a> {
    graph: &'a LayoutGraph,
    root: Option<usize>,
    decorated_canvas: bool,
    all: Group,
}

impl<'a> DecorationFrame<'a> {
    pub(super) fn new(
        graph: &'a LayoutGraph,
        root: Option<usize>,
        children: &[usize],
        bodies: &[NodeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Self>, Error> {
        let has_fixed_caption = |node: &LayoutNode| {
            let decoration = node.packing_decoration;
            node.label.is_some()
                && decoration.label_position_fixed
                && decoration
                    .label_position
                    .is_some_and(CaptionPosition::outside)
        };
        if !children
            .iter()
            .any(|&slot| has_fixed_caption(&graph.nodes[slot]))
        {
            return Ok(None);
        }
        let mut frame = Self {
            graph,
            root,
            decorated_canvas: root.is_none() && graph.edges.is_empty(),
            all: Group::default(),
        };
        if frame.decorated_canvas {
            let mut unplaced = 0;
            for &slot in children {
                step(work)?;
                let node = &graph.nodes[slot];
                let decoration = node.packing_decoration;
                if let Some(label) = &node.label
                    && !decoration.label_position_fixed
                    && (label.width > bodies[slot].width || label.height > bodies[slot].height)
                {
                    unplaced += 1;
                    if unplaced > 1
                        || decoration.icon_position_fixed
                            && decoration
                                .icon_position
                                .is_some_and(CaptionPosition::outside)
                    {
                        frame.decorated_canvas = false;
                        break;
                    }
                }
            }
        }
        for &slot in children {
            step(work)?;
            let node = &graph.nodes[slot];
            if has_fixed_caption(node) && frame.admits(node) {
                frame.all = frame.group(children, bodies, work)?;
                return Ok(Some(frame));
            }
        }
        Ok(None)
    }

    fn admits(&self, node: &LayoutNode) -> bool {
        let decoration = node.packing_decoration;
        node.children.is_empty()
            && node.incident_edges.is_empty()
            && matches!(node.shape, Shape::Square | Shape::Table)
            && !decoration.is_3d
            && !decoration.is_multiple
            && (self.decorated_canvas || decoration.icon_position.is_none())
    }

    fn group(
        &self,
        slots: &[usize],
        bodies: &[NodeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<Group, Error> {
        let mut group = Group::default();
        for &slot in slots {
            step(work)?;
            let node = &self.graph.nodes[slot];
            if node.parent != self.root || !self.admits(node) {
                continue;
            }
            group.bodies.push(slot);
            let body = body_box(&bodies[slot]);
            let mut add = |position: CaptionPosition, width, height| {
                let mut offset = position.bounds(body, PortShape::Square, width, height);
                offset.x -= body.x;
                offset.y -= body.y;
                group.decorations.push(Decoration {
                    owner: slot,
                    offset,
                });
            };
            let decoration = node.packing_decoration;
            if decoration.label_position_fixed
                && let (Some(label), Some(position)) = (&node.label, decoration.label_position)
                && position.outside()
            {
                add(position, label.width, label.height);
            }
            if decoration.icon_position_fixed
                && let Some(position) = decoration.icon_position
                && position.outside()
            {
                let size = painted_outside_icon_size(body.width, body.height);
                add(position, size, size);
            }
        }
        Ok(group)
    }

    pub(super) fn all(&self) -> Comparisons<'_> {
        self.all.between(None)
    }

    pub(super) fn trial(
        &self,
        packed: &[usize],
        moving: &[usize],
        bodies: &[NodeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<[Group; 2], Error> {
        Ok([
            self.group(packed, bodies, work)?,
            self.group(moving, bodies, work)?,
        ])
    }
}

#[derive(Default)]
pub(super) struct Group {
    bodies: Vec<usize>,
    decorations: Vec<Decoration>,
}

impl Group {
    pub(super) fn between<'a>(&'a self, other: Option<&'a Self>) -> Comparisons<'a> {
        Comparisons {
            first: self,
            second: other.unwrap_or(self),
            split: other.is_some(),
        }
    }

    fn body_overlaps(
        &self,
        other: &Self,
        bodies: &[NodeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<usize, Error> {
        let mut count = 0;
        for &decoration in &self.decorations {
            step(work)?;
            let caption = decoration.placed(bodies);
            for &slot in &other.bodies {
                step(work)?;
                if decoration.owner != slot && boxes_overlap(caption, body_box(&bodies[slot]), 0.0)
                {
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Comparisons<'a> {
    first: &'a Group,
    second: &'a Group,
    split: bool,
}

impl Comparisons<'_> {
    pub(super) fn counts(
        self,
        bodies: &[NodeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<[usize; 2], Error> {
        let mut body_hits = self.first.body_overlaps(self.second, bodies, work)?;
        if self.split {
            body_hits += self.second.body_overlaps(self.first, bodies, work)?;
        }
        let mut pairs = 0;
        for (index, &owner) in self.first.decorations.iter().enumerate() {
            step(work)?;
            let caption = owner.placed(bodies);
            let start = if self.split { 0 } else { index + 1 };
            for &other in &self.second.decorations[start..] {
                step(work)?;
                if owner.owner != other.owner && boxes_overlap(caption, other.placed(bodies), 0.0) {
                    pairs += 1;
                }
            }
        }
        Ok([body_hits, pairs])
    }
}

#[derive(Clone, Copy)]
struct Decoration {
    owner: usize,
    offset: Box,
}

impl Decoration {
    fn placed(self, bodies: &[NodeGeometry]) -> Box {
        let body = &bodies[self.owner];
        Box {
            x: body.x + self.offset.x,
            y: body.y + self.offset.y,
            ..self.offset
        }
    }
}

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label_geometry::{CaptionAlignment as Align, CaptionPosition as Position};
    use crate::layout_graph::Label;
    use crate::limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS};
    use crate::placement::repack::{PackScope, PackedRoutes, repack_routed_scope};
    use crate::placement::routed_inventory::tests::positioned;
    use crate::{Layout, Point};

    fn fixture() -> (LayoutGraph, Layout) {
        let (mut graph, layout) = positioned(
            &[
                ("first", None, [0.0, 0.0, 20.0, 20.0]),
                ("second", None, [40.0, 0.0, 20.0, 20.0]),
                ("third", None, [80.0, 40.0, 20.0, 20.0]),
            ],
            &[],
        );
        for (index, position, width) in [
            (0, Position::Right(Align::Middle), 50.0),
            (1, Position::Left(Align::Middle), 10.0),
        ] {
            let node = &mut graph.nodes[index];
            node.label = Some(Label {
                text: node.absolute_id.clone(),
                width,
                height: 12.0,
            });
            node.packing_decoration.label_position = Some(position);
            node.packing_decoration.label_position_fixed = true;
        }
        graph.nodes[0].packing_decoration.icon_position = Some(Position::Top(Align::Near));
        graph.nodes[0].packing_decoration.icon_position_fixed = true;
        (graph, layout)
    }

    fn guard() -> WorkGuard<'static> {
        WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap()
    }

    #[test]
    fn fixed_captions_and_icons_keep_the_reference_cross_group_counts() {
        let (graph, mut layout) = fixture();
        let mut work = guard();
        let frame = DecorationFrame::new(&graph, None, &[0, 1, 2], &layout.nodes, &mut work)
            .unwrap()
            .unwrap();
        assert_eq!(work.used(), 7);
        let before = work.used();
        assert_eq!(frame.all().counts(&layout.nodes, &mut work), Ok([1, 1]));
        assert_eq!(work.used() - before, 18);

        let before = work.used();
        let [stationary, translated] = frame
            .trial(&[0, 2], &[1], &layout.nodes, &mut work)
            .unwrap();
        assert_eq!(work.used() - before, 3);
        let comparison = stationary.between(Some(&translated));
        let before = work.used();
        assert_eq!(comparison.counts(&layout.nodes, &mut work), Ok([1, 1]));
        assert_eq!(work.used() - before, 11);

        layout.nodes[1].y += 60.0;
        let before = work.used();
        assert_eq!(comparison.counts(&layout.nodes, &mut work), Ok([0, 0]));
        assert_eq!(work.used() - before, 11);
    }

    #[test]
    fn packs_fixed_captions_away_from_bodies_and_each_other() {
        let (graph, layout) = fixture();
        let packed = repack_routed_scope(
            &layout.nodes,
            PackScope {
                graph: &graph,
                components: &[vec![0], vec![1], vec![2]],
                anchors: &[],
                children: &[0, 1, 2],
                ancestors: &[vec![], vec![], vec![]],
                frame: None,
            },
            PackedRoutes {
                endpoints: &[],
                paths: &[],
                anchors: &[],
                allow_above: true,
                allow_left: true,
            },
            &mut guard(),
        )
        .unwrap()
        .unwrap();
        let positions: Vec<_> = packed
            .iter()
            .map(|node| Point {
                x: node.x,
                y: node.y,
            })
            .collect();
        assert_eq!(
            positions,
            [
                Point { x: 0.0, y: 0.0 },
                Point { x: 5.0, y: -79.0 },
                Point { x: 45.0, y: -79.0 },
            ]
        );
    }
}
