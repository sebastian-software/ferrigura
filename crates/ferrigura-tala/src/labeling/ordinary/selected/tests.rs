// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{fixed_caption_test,atomicity_test,refine_test}.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::compound::{
    EdgeCaptionLocation, PositionedNodeCaption, place_positioned_captions,
    place_positioned_edge_captions,
};
use crate::limits::CancelReason;
use crate::route_output::Anchor;
use crate::{Edge, EdgeGeometry, Graph, Layout, Node, NodeGeometry};

use super::*;

struct Fixture {
    source: Graph,
    graph: LayoutGraph,
    bodies: Vec<Box>,
    paths: Vec<Vec<Point>>,
    captions: EdgeCaptionSelection,
}

impl Fixture {
    fn new(bodies: Vec<Box>, edges: &[(usize, usize, f64, f64)], paths: Vec<Vec<Point>>) -> Self {
        let source = Graph {
            direction: None,
            nodes: bodies
                .iter()
                .enumerate()
                .map(|(index, body)| Node {
                    id: format!("n{index}"),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".into(),
                    width: body.width,
                    height: body.height,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: edges
                .iter()
                .enumerate()
                .map(|(index, &(from, to, width, height))| Edge {
                    id: format!("e{index}"),
                    source: format!("n{from}"),
                    target: format!("n{to}"),
                    source_arrow: false,
                    target_arrow: true,
                    label: "caption".into(),
                    label_width: width,
                    label_height: height,
                })
                .collect(),
        };
        let graph = LayoutGraph::translate(&source).unwrap();
        let captions = EdgeCaptionSelection {
            requested: (0..edges.len()).collect(),
            edge_locations: vec![None; edges.len()],
            node_captions: vec![None; bodies.len()],
            node_icons: vec![],
            arrowhead_boxes: vec![],
        };
        Self {
            source,
            graph,
            bodies,
            paths,
            captions,
        }
    }

    fn atomicity() -> Self {
        let mut fixture = Self::new(
            (0..32)
                .map(|index| {
                    rect(
                        f64::from(index % 8) * 300.0,
                        f64::from(index / 8) * 300.0,
                        40.0,
                        40.0,
                    )
                })
                .collect(),
            &[(0, 1, 40.0, 20.0), (8, 9, 40.0, 20.0)],
            vec![
                horizontal(40.0, 300.0, 20.0),
                horizontal(40.0, 300.0, 320.0),
            ],
        );
        fixture.captions.node_captions[0] = Some(PositionedNodeCaption {
            bounds: rect(0.0, 0.0, 50.0, 20.0),
            outside: false,
        });
        fixture.captions.node_icons = vec![None; fixture.bodies.len()];
        fixture.captions.node_icons[0] = Some(rect(0.0, 0.0, 30.0, 30.0));
        fixture
    }

    fn run(&self, cancel: Cancellation<'_>, limit: i64) -> Result<PositionedEdgeCaptions, Error> {
        place_with_limit(
            &self.graph,
            &self.bodies,
            &self.paths,
            &[],
            &self.captions,
            cancel,
            limit,
        )
    }

    fn layout(&self) -> Layout {
        Layout {
            nodes: self
                .source
                .nodes
                .iter()
                .zip(&self.bodies)
                .map(|(node, body)| NodeGeometry {
                    id: node.id.clone(),
                    x: body.x,
                    y: body.y,
                    width: body.width,
                    height: body.height,
                })
                .collect(),
            edges: self
                .source
                .edges
                .iter()
                .zip(&self.paths)
                .map(|(edge, path)| EdgeGeometry {
                    id: edge.id.clone(),
                    points: path.clone(),
                    label: None,
                })
                .collect(),
        }
    }

    fn assert_unchanged_and_retry(&self) {
        assert!(self.captions.edge_locations.iter().all(Option::is_none));
        assert_eq!(
            self.captions.node_captions[0].unwrap().bounds,
            rect(0.0, 0.0, 50.0, 20.0)
        );
        assert_eq!(
            self.captions.node_icons[0],
            Some(rect(0.0, 0.0, 30.0, 30.0))
        );
        assert_eq!(self.paths[0], horizontal(40.0, 300.0, 20.0));
        let retry = self.run(Cancellation::None, MAX_WORK).unwrap();
        assert_eq!(retry.work, 346);
        assert_eq!(
            retry.edge_boxes,
            [
                Some(rect(150.0, -7.0, 40.0, 20.0)),
                Some(rect(150.0, 294.0, 40.0, 20.0))
            ]
        );
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Box {
    Box {
        x,
        y,
        width,
        height,
    }
}

fn horizontal(start: f64, end: f64, y: f64) -> Vec<Point> {
    vec![Point { x: start, y }, Point { x: end, y }]
}

#[test]
fn selected_label_avoids_fixed_node_caption() {
    let mut fixture = Fixture::new(
        vec![rect(0.0, 0.0, 40.0, 40.0), rect(340.0, 0.0, 40.0, 40.0)],
        &[(0, 1, 60.0, 16.0)],
        vec![horizontal(40.0, 340.0, 20.0)],
    );
    let free = fixture.run(Cancellation::None, MAX_WORK).unwrap();
    assert_eq!(free.work, 31);
    assert_eq!(free.edge_boxes, [Some(rect(160.0, -3.0, 60.0, 16.0))]);
    let bounds = free.edge_boxes[0].unwrap();
    fixture.source.nodes.push(Node {
        id: "n2".into(),
        parent_id: None,
        direction: None,
        is_group: false,
        shape: "rect".into(),
        width: 20.0,
        height: 20.0,
        label: "fixed".into(),
        label_width: 60.0,
        label_height: 16.0,
    });
    fixture.graph = LayoutGraph::translate(&fixture.source).unwrap();
    fixture.bodies.push(rect(180.0, 18.0, 20.0, 20.0));
    fixture
        .captions
        .node_captions
        .push(Some(PositionedNodeCaption {
            bounds,
            outside: true,
        }));
    fixture.captions.edge_locations[0] = Some(EdgeCaptionLocation {
        anchor: free.edge_labels[0].unwrap().anchor,
        percentage: 0.0,
        fixed: false,
    });
    let placed = fixture.run(Cancellation::None, MAX_WORK).unwrap();
    assert_eq!(placed.work, 65);
    assert_eq!(
        placed.edge_labels[0].unwrap().anchor,
        Anchor::OutsideTopLeft
    );
    assert_eq!(placed.edge_boxes, [Some(rect(85.0, -3.0, 60.0, 16.0))]);
    assert_eq!(fixture.captions.node_captions[2].unwrap().bounds, bounds);
}

#[test]
fn selected_label_respects_fixed_edge_anchor_and_percentage() {
    let mut fixture = Fixture::new(
        vec![rect(0.0, 0.0, 40.0, 40.0), rect(300.0, 0.0, 40.0, 40.0)],
        &[(0, 1, 80.0, 20.0), (0, 1, 80.0, 20.0)],
        vec![horizontal(40.0, 300.0, 20.0); 2],
    );
    fixture.captions.requested = vec![1, 0];
    for (anchor, fixed_box, other_box) in [
        (
            Anchor::InsideMiddleCenter,
            rect(130.0, 10.0, 80.0, 20.0),
            rect(215.0, -7.0, 80.0, 20.0),
        ),
        (
            Anchor::OutsideTopCenter,
            rect(130.0, -7.0, 80.0, 20.0),
            rect(130.0, 27.0, 80.0, 20.0),
        ),
    ] {
        fixture.captions.edge_locations[0] = Some(EdgeCaptionLocation {
            anchor,
            percentage: 0.25,
            fixed: true,
        });
        let placed = fixture.run(Cancellation::None, MAX_WORK).unwrap();
        let fixed = placed.edge_labels[0].unwrap();
        assert_eq!(fixed.anchor, anchor);
        assert_eq!(fixed.percentage, 0.25);
        assert_eq!(placed.edge_boxes, [Some(fixed_box), Some(other_box)]);
        assert_eq!(placed.work, 2187);
    }
}

#[test]
fn selected_label_cancellation_during_overlap_is_atomic() {
    let fixture = Fixture::atomicity();
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == 10).then_some(CancelReason::Cancelled)
    };
    assert!(matches!(
        fixture.run(Cancellation::Poll(&cancel), MAX_WORK),
        Err(Error::Cancelled)
    ));
    assert_eq!(polls.get(), 10);
    fixture.assert_unchanged_and_retry();
}

#[test]
fn selected_label_work_limit_during_overlap_is_atomic() {
    let fixture = Fixture::atomicity();
    assert!(matches!(
        fixture.run(Cancellation::None, 320),
        Err(Error::WorkLimit)
    ));
    assert!(matches!(
        fixture.run(Cancellation::None, 345),
        Err(Error::WorkLimit)
    ));
    assert_eq!(fixture.run(Cancellation::None, 346).unwrap().work, 346);
    fixture.assert_unchanged_and_retry();
}

#[test]
fn selected_label_panic_during_overlap_is_atomic() {
    let fixture = Fixture::atomicity();
    let polls = Cell::new(0);
    let panic_during_overlap = || {
        polls.set(polls.get() + 1);
        if polls.get() == 10 {
            panic!("label placement test panic");
        }
        None
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        fixture.run(Cancellation::Poll(&panic_during_overlap), MAX_WORK)
    }));
    let Err(error) = result else {
        panic!("label placement did not propagate panic")
    };
    assert_eq!(
        error.downcast_ref::<&str>().copied(),
        Some("label placement test panic")
    );
    assert_eq!(polls.get(), 10);
    fixture.assert_unchanged_and_retry();
}

#[test]
fn selected_label_rejects_preexisting_cancellation() {
    let fixture = Fixture::atomicity();
    let cancel = || Some(CancelReason::Cancelled);
    assert!(matches!(
        place_positioned_edge_captions(
            &fixture.source,
            fixture.layout(),
            &[],
            &fixture.captions,
            Cancellation::Poll(&cancel),
        ),
        Err(Error::Cancelled)
    ));
}

#[test]
fn positioned_captions_reject_duplicates_within_each_edge_list() {
    let mut fixture = Fixture::atomicity();
    let mut layout = fixture.layout();
    layout.edges[1].id = layout.edges[0].id.clone();
    assert!(matches!(
        place_positioned_captions(&fixture.source, layout, &[]),
        Err(Error::InvalidGraph)
    ));
    fixture.captions.requested = vec![0, 0];
    assert!(matches!(
        place_positioned_edge_captions(
            &fixture.source,
            fixture.layout(),
            &[],
            &fixture.captions,
            Cancellation::None,
        ),
        Err(Error::InvalidGraph)
    ));
    fixture.captions.requested = vec![0];
    fixture.captions.edge_locations[1] = Some(EdgeCaptionLocation {
        anchor: Anchor::OutsideTopCenter,
        percentage: 0.0,
        fixed: false,
    });
    assert!(
        place_positioned_edge_captions(
            &fixture.source,
            fixture.layout(),
            &[],
            &fixture.captions,
            Cancellation::None,
        )
        .is_ok()
    );
}
