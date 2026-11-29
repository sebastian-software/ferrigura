use super::*;

fn text_box(x: f64) -> Ink {
    Ink::text(Rectangle {
        x,
        y: 0.0,
        width: 20.0,
        height: 10.0,
    })
}

#[test]
fn label_repair_cannot_worsen_another_overlap() {
    let before = [text_box(10.0)];
    let after = [text_box(20.0)];
    let obstacles = [text_box(-1.0), text_box(29.0)];
    let mut work = usize::MAX;
    assert_eq!(
        text_clearance_gain(&before, &after, &obstacles, &mut work),
        Ok(None)
    );
    assert_eq!(
        text_clearance_gain(&before, &after, &obstacles[..1], &mut work),
        Ok(Some(1))
    );
}

#[test]
fn moves_a_straight_lane_off_an_outside_node_caption() {
    use crate::layout_graph::Appearance;

    let nodes = [0.0, 300.0].map(|x| NodeGeometry {
        id: x.to_string(),
        x,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    });
    let edges = [OrdinaryEdge {
        owners: [0, 1],
        arrowheads: [String::new(), "triangle".to_owned()],
        appearance: Appearance::default(),
        invisible: false,
    }];
    let captions = [
        Some(SelectedNodeText {
            area: box_from([105.0, 40.0, 40.0, 20.0]),
            outside: true,
        }),
        None,
    ];
    let input = [point([100.0, 50.0]), point([300.0, 50.0])];
    let expected = [point([100.0, 31.0]), point([300.0, 31.0])];
    let mut paths = [input.to_vec()];
    let mut work = usize::MAX;
    refine_ordinary_label_routes(
        &nodes,
        &edges,
        &mut paths,
        &captions,
        &[SelectedRouteLabels::default()],
        |_, _, _| Ok(SelectedRouteText::default()),
        &mut work,
    )
    .unwrap();
    assert_eq!(paths[0], expected);

    let mut paths = [input.to_vec()];
    let mut work = usize::MAX - work - 1;
    refine_ordinary_label_routes(
        &nodes,
        &edges,
        &mut paths,
        &captions,
        &[SelectedRouteLabels::default()],
        |_, _, _| Ok(SelectedRouteText::default()),
        &mut work,
    )
    .unwrap();
    assert_eq!(paths[0], input);
}

#[derive(serde::Deserialize)]
struct GoCase {
    case: usize,
    nodes: Vec<NodeGeometry>,
    labels: Vec<Option<GoNodeLabel>>,
    edges: Vec<GoEdge>,
    after: Vec<Vec<[f64; 2]>>,
}

#[derive(serde::Deserialize)]
struct GoNodeLabel {
    area: [f64; 4],
    outside: bool,
}

#[derive(serde::Deserialize)]
struct GoEdge {
    owners: [usize; 2],
    arrowheads: [String; 2],
    text: Option<GoEdgeLabel>,
    points: Vec<[f64; 2]>,
}

#[derive(serde::Deserialize)]
struct GoEdgeLabel {
    position: GoLabelPosition,
    size: [f64; 2],
    paint: [f64; 4],
}

#[derive(serde::Deserialize)]
enum GoLabelPosition {
    TopCenter,
    TopRight,
    BottomCenter,
}

impl GoEdgeLabel {
    fn painted_label(&self, path: &[Point]) -> Rectangle {
        let fraction = match self.position {
            GoLabelPosition::TopRight => 0.75,
            GoLabelPosition::TopCenter | GoLabelPosition::BottomCenter => 0.5,
        };
        let [width, height] = self.size;
        let offset = if matches!(self.position, GoLabelPosition::BottomCenter) {
            1.0
        } else {
            -1.0
        };
        let mut remaining = fraction * length(path);
        for pair in path.windows(2) {
            let segment_length = length(pair);
            if remaining <= segment_length {
                let [a, b] = [pair[0], pair[1]];
                let t = remaining / segment_length;
                let unit_x = offset * (a.y - b.y) / segment_length;
                let unit_y = offset * (b.x - a.x) / segment_length;
                let x = a.x * (1.0 - t) + b.x * t + unit_x * (6.5 + width / 2.0);
                let y = a.y * (1.0 - t) + b.y * t + unit_y * (6.5 + height / 2.0);
                let chop = |v| (f64::from((v * 10_000.0) as f32) / 10_000.0).round();
                return box_from([
                    chop(x - width / 2.0) - 2.0,
                    chop(y - height / 2.0),
                    width + 4.0,
                    height,
                ]);
            }
            remaining -= segment_length;
        }
        unreachable!("the retained label fits its route")
    }
}

fn point([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}

fn box_from([x, y, width, height]: [f64; 4]) -> Rectangle {
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn matches_exact_selected_label_clearance_on_two_pinned_go_cycle_drawings() {
    use crate::layout_graph::Appearance;

    let cases: Vec<GoCase> = serde_json::from_str(include_str!("outside-labels.json")).unwrap();
    for case in cases {
        let edges = case
            .edges
            .iter()
            .map(|edge| OrdinaryEdge {
                owners: edge.owners,
                arrowheads: edge.arrowheads.clone(),
                appearance: Appearance::default(),
                invisible: false,
            })
            .collect::<Vec<_>>();
        let mut paths = case
            .edges
            .iter()
            .map(|edge| edge.points.iter().copied().map(point).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        let node_text = case
            .labels
            .iter()
            .map(|text| {
                text.as_ref().map(|t| SelectedNodeText {
                    area: box_from(t.area),
                    outside: t.outside,
                })
            })
            .collect::<Vec<_>>();
        let authored = case
            .edges
            .iter()
            .map(|edge| SelectedRouteLabels {
                main: edge.text.is_some(),
                endpoints: [false; 2],
            })
            .collect::<Vec<_>>();
        for (edge, path) in case.edges.iter().zip(&paths) {
            if let Some(state) = &edge.text {
                assert_eq!(
                    state.painted_label(path),
                    box_from(state.paint),
                    "case {}",
                    case.case
                );
            }
        }
        let mut work = usize::MAX;
        refine_ordinary_label_routes(
            &case.nodes,
            &edges,
            &mut paths,
            &node_text,
            &authored,
            |edge, path, _| {
                Ok(SelectedRouteText {
                    main: case.edges[edge]
                        .text
                        .as_ref()
                        .map(|state| state.painted_label(path)),
                    endpoints: [None; 2],
                })
            },
            &mut work,
        )
        .unwrap();
        let expected = case
            .after
            .into_iter()
            .map(|path| path.into_iter().map(point).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(paths, expected, "case {}", case.case);
    }
}

#[test]
fn selected_route_inspection_rejects_a_new_through_crossing() {
    use crate::layout_graph::Appearance;

    let nodes = [[0.0, 0.0], [100.0, 0.0], [50.0, 0.0], [50.0, 100.0]].map(|[x, y]| NodeGeometry {
        id: String::new(),
        x,
        y,
        width: 0.0,
        height: 0.0,
    });
    let edges = [[0, 1], [2, 3]].map(|owners| OrdinaryEdge {
        owners,
        arrowheads: Default::default(),
        appearance: Appearance::default(),
        invisible: false,
    });
    let before = [
        [[0.0, 0.0], [100.0, 0.0]].map(point).to_vec(),
        [[50.0, 0.0], [50.0, 100.0]].map(point).to_vec(),
    ];
    let after = [
        [[0.0, 10.0], [100.0, 10.0]].map(point).to_vec(),
        before[1].clone(),
    ];
    let mut work = usize::MAX;
    let text = |_: usize, _: &[Point], _: &mut usize| Ok(SelectedRouteText::default());
    assert_eq!(
        selected_routes_are_safe(&nodes, &edges, &before, &after, &[None; 4], text, &mut work),
        Ok(false)
    );
    assert_eq!(
        selected_routes_are_safe(&nodes, &edges, &after, &before, &[None; 4], text, &mut work),
        Ok(true)
    );
}
