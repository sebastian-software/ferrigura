// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/placement_axes_test.go.

use super::*;
use crate::placement_axes::cases::{Fixture, fixtures};

#[test]
fn horizontal_source_orientation_considers_whole_drawing() {
    for fixture in fixtures().into_iter().take(3) {
        let graph = fixture.graph();
        let layout = crate::layout(&graph).unwrap();
        let [a, b, c] = [&layout.nodes[1], &layout.nodes[2], &layout.nodes[3]];
        if fixture.outcome == "accepted" {
            assert!(a.x < b.x && b.x < c.x, "{}", fixture.name);
            assert!(a.y == b.y && b.y == c.y, "{}", fixture.name);
        } else {
            assert!(a.y < b.y && b.y < c.y, "{}", fixture.name);
            assert!(a.x == b.x && b.x == c.x, "{}", fixture.name);
        }
    }
}

#[test]
fn optional_orientation_keeps_or_replaces_the_complete_selected_seed() {
    for fixture in fixtures().into_iter().filter(Fixture::is_compound) {
        let input = fixture.graph();
        let workspace =
            CompoundWorkspace::new(&input, LayoutGraph::translate(&input).unwrap()).unwrap();
        let ordinary = workspace
            .seed(fixture.seed, OrientationTrial::default())
            .unwrap();
        assert_eq!(
            ordinary.candidate.orientation.source_eligible,
            fixture.trial == "source"
        );
        assert_eq!(
            ordinary.candidate.orientation.direction_eligible,
            fixture.trial == "distinct"
        );
        let selected = workspace.select(&LayoutRun::with_defaults()).unwrap();
        assert_eq!(selected.seed, fixture.seed, "{}", fixture.name);
        if let Some(refined) = &fixture.refined_edge {
            let retained = &ordinary.candidate.output.layout;
            assert_eq!(selected.layout.nodes, retained.nodes, "{}", fixture.name);
            let changed = selected
                .layout
                .edges
                .iter()
                .zip(&retained.edges)
                .filter(|(selected, ordinary)| selected != ordinary)
                .map(|(selected, _)| &selected.id)
                .collect::<Vec<_>>();
            assert_eq!(changed, [refined], "{}", fixture.name);
        } else {
            assert_eq!(
                selected.layout == ordinary.candidate.output.layout,
                fixture.outcome != "accepted",
                "{}",
                fixture.name
            );
        }
        assert_eq!(
            selected.layout,
            crate::layout(&input).unwrap(),
            "{}",
            fixture.name
        );
    }
}

#[test]
fn positioned_caption_entry_point_observes_cancellation() {
    let fixture = fixtures().into_iter().find(Fixture::is_compound).unwrap();
    let graph = fixture.graph();
    let layout = crate::layout(&graph).unwrap();
    let cancel = || Some(crate::limits::CancelReason::Cancelled);
    assert!(matches!(
        place_positioned_captions_with_cancellation(
            &graph,
            layout,
            &[],
            Cancellation::Poll(&cancel)
        ),
        Err(Error::Cancelled)
    ));
}

// Source: internal/engine/compound_candidate_test.go
fn rigid_trial_fixture() -> (Graph, Layout) {
    use crate::{Edge, Node};

    let bodies = [
        ("first", None, 0.0, 0.0, 100.0, 80.0),
        ("compound", None, 400.0, 0.0, 300.0, 200.0),
        ("last", None, 800.0, 0.0, 100.0, 80.0),
        ("parallel", None, 1_200.0, 0.0, 100.0, 80.0),
        ("child-a", Some("compound"), 460.0, 60.0, 60.0, 40.0),
        ("child-b", Some("compound"), 580.0, 100.0, 60.0, 40.0),
    ];
    let connections = [(0, 4), (4, 5), (5, 2), (0, 3), (3, 2)];
    let graph = Graph {
        direction: None,
        nodes: bodies
            .iter()
            .map(|&(id, parent, _, _, width, height)| Node {
                id: id.to_owned(),
                parent_id: parent.map(String::from),
                direction: (id == "compound").then(|| String::from("LR")),
                is_group: id == "compound",
                shape: String::from("rect"),
                width,
                height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: connections
            .iter()
            .enumerate()
            .map(|(index, &(from, to))| Edge {
                id: index.to_string(),
                source: bodies[from].0.to_owned(),
                target: bodies[to].0.to_owned(),
                source_arrow: false,
                target_arrow: true,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let center = |slot: usize| {
        let (_, _, x, y, width, height) = bodies[slot];
        Point {
            x: x + width / 2.0,
            y: y + height / 2.0,
        }
    };
    let selected = Layout {
        nodes: bodies
            .iter()
            .map(|&(id, _, x, y, width, height)| NodeGeometry {
                id: id.to_owned(),
                x,
                y,
                width,
                height,
            })
            .collect(),
        edges: connections
            .iter()
            .enumerate()
            .map(|(index, &(from, to))| EdgeGeometry {
                id: index.to_string(),
                points: vec![center(from), center(to)],
                label: None,
            })
            .collect(),
    };
    (graph, selected)
}

#[test]
fn rigid_candidate_reroutes_an_isolated_selected_drawing() {
    use crate::layout_graph::Direction;

    let (graph, selected) = rigid_trial_fixture();
    let original = serde_json::to_vec(&selected).unwrap();
    let workspace =
        CompoundWorkspace::new(&graph, LayoutGraph::translate(&graph).unwrap()).unwrap();
    let routing = workspace.shared_routing.as_ref().unwrap();
    let translated = workspace.translated.clone();
    let restored = routing.global.clone();
    let candidate = workspace
        .reroute_rigid(1, &selected, routing, &[])
        .unwrap()
        .candidate;
    assert_eq!(serde_json::to_vec(&selected).unwrap(), original);
    assert_eq!(workspace.translated, translated);
    assert_eq!(routing.global, restored);

    let moved = &candidate.output.layout;
    assert_ne!(moved, &selected);
    assert_eq!(moved.nodes.len(), selected.nodes.len());
    assert_eq!(moved.edges.len(), selected.edges.len());
    let container = &moved.nodes[1];
    let child = &moved.nodes[4];
    assert_eq!(container.id, "compound");
    assert_eq!(child.id, "child-a");
    assert_eq!([child.x - container.x, child.y - container.y], [60.0, 60.0]);
    assert_eq!(
        candidate
            .routing
            .global
            .nodes
            .iter()
            .find(|node| node.input_index == 1)
            .unwrap()
            .direction,
        Some(Direction::Right)
    );

    let on_border = |body: &NodeGeometry, point: Point| {
        let right = body.x + body.width;
        let bottom = body.y + body.height;
        ((body.x..=right).contains(&point.x) && (point.y == body.y || point.y == bottom))
            || ((body.y..=bottom).contains(&point.y) && (point.x == body.x || point.x == right))
    };
    for (edge, authored) in moved.edges.iter().zip(&graph.edges) {
        let body = |id: &str| moved.nodes.iter().find(|node| node.id == id).unwrap();
        assert!(edge.points.len() >= 2);
        assert!(on_border(body(&authored.source), edge.points[0]));
        assert!(on_border(
            body(&authored.target),
            *edge.points.last().unwrap()
        ));
    }
    let repeated = workspace.reroute_rigid(1, &selected, routing, &[]).unwrap();
    assert_eq!(&repeated.candidate.output.layout, moved);
    assert_eq!(
        repeated.candidate.output.evaluation,
        candidate.output.evaluation
    );
}

#[test]
fn rigid_candidate_skips_fixed_and_ordinary_drawings() {
    let (fixed, selected) = rigid_trial_fixture();
    let mut translated = LayoutGraph::translate(&fixed).unwrap();
    let slot = translated
        .nodes
        .iter()
        .position(|node| node.input_index == 4)
        .unwrap();
    let child = &selected.nodes[4];
    translated.nodes[slot].fixed_top_left = Some(Point {
        x: child.x,
        y: child.y,
    });
    let order = CompoundRoutingOrder::new(&translated).unwrap();
    assert!(
        rigid::proposal(&fixed, &translated, &selected, &order)
            .unwrap()
            .is_none()
    );

    let (mut ordinary, mut selected) = rigid_trial_fixture();
    ordinary.nodes.truncate(4);
    ordinary.edges.clear();
    selected.nodes.truncate(4);
    selected.edges.clear();
    ordinary.nodes[1].is_group = false;
    for (index, (node, body)) in ordinary
        .nodes
        .iter_mut()
        .zip(&mut selected.nodes)
        .enumerate()
    {
        node.width = 100.0;
        node.height = 80.0;
        body.width = node.width;
        body.height = node.height;
        body.x = f64::from(u32::try_from(index).unwrap()) * 200.0;
    }
    let translated = LayoutGraph::translate(&ordinary).unwrap();
    let order = CompoundRoutingOrder::new(&translated).unwrap();
    assert!(
        rigid::proposal(&ordinary, &translated, &selected, &order)
            .unwrap()
            .is_none()
    );
}
