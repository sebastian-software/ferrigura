use super::*;

#[test]
fn rectangular_trace_keeps_its_fractional_port() {
    let shape = PositionedOutline {
        shape: ShapeOutline::Rectangle,
        area: Rectangle {
            x: 10.25,
            y: 20.75,
            width: 100.0,
            height: 50.0,
        },
    };
    let port = Point { x: 35.25, y: 20.75 };
    assert_eq!(
        trace_shape_border(shape, port, Point { x: 35.25, y: 0.0 }),
        port
    );
}

fn traces_live_go_oracle(path: &str) {
    #[derive(serde::Deserialize, Debug)]
    struct Case {
        shape: String,
        area: [f64; 4],
        port: [f64; 2],
        adjacent: [f64; 2],
        want: [f64; 2],
    }
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let mut mismatches = 0;
    for (index, case) in cases.iter().enumerate() {
        let [x, y, width, height] = case.area;
        let shape = match case.shape.as_str() {
            "Diamond" => ShapeOutline::Diamond,
            "Hexagon" => ShapeOutline::Hexagon,
            "Circle" => ShapeOutline::Circle,
            "Oval" => ShapeOutline::Oval,
            "Cylinder" => ShapeOutline::Cylinder,
            "Step" => ShapeOutline::Step,
            _ => unreachable!(),
        };
        let point = |[x, y]: [f64; 2]| Point { x, y };
        let outline = PositionedOutline {
            shape,
            area: Rectangle {
                x,
                y,
                width,
                height,
            },
        };
        let actual = trace_shape_border(outline, point(case.port), point(case.adjacent));
        let expected = point(case.want);
        if actual != expected {
            if mismatches < 20 {
                eprintln!("index={index} {case:?} actual={actual:?}");
            }
            mismatches += 1;
        }
    }
    assert_eq!(mismatches, 0);
}

#[test]
fn shaped_endpoints_match_all_14400_pinned_go_traces() {
    use crate::go_rand::GoRand;

    let mut rng = GoRand::new(1103);
    let mut draw = |n| f64::from(u32::try_from(rng.int31n(n)).unwrap());
    let mut fingerprint = 14_695_981_039_346_656_037_u64;
    for trial in 0..2400 {
        let x = (draw(1908) - 840.0) / 4.0;
        let y = (draw(2400) - 1000.0) / 4.0;
        let width = (2.0 + draw(1500)) / 4.0;
        let height = (2.0 + draw(1500)) / 4.0;
        let fraction = (1.0 + draw(999)) / 1000.0;
        let [port_x, port_y] = match trial % 4 {
            0 => [x + width * fraction, y],
            1 => [x + width, y + height * fraction],
            2 => [x + width * fraction, y + height],
            _ => [x, y + height * fraction],
        };
        let port = Point {
            x: port_x,
            y: port_y,
        };
        let dx = (1.0 + draw(800)) / 4.0;
        let dy = (1.0 + draw(800)) / 4.0;
        let mut adjacent = port;
        match trial % 4 {
            0 => adjacent.y -= dy,
            1 => adjacent.x += dx,
            2 => adjacent.y += dy,
            _ => adjacent.x -= dx,
        }
        if trial % 7 == 0 {
            adjacent.x += dx / 4.0;
            adjacent.y -= dy / 4.0;
        }
        if trial % 29 == 0 {
            adjacent = port;
        }
        let area = Rectangle {
            x,
            y,
            width,
            height,
        };
        for shape in [
            ShapeOutline::Diamond,
            ShapeOutline::Hexagon,
            ShapeOutline::Circle,
            ShapeOutline::Oval,
            ShapeOutline::Cylinder,
            ShapeOutline::Step,
        ] {
            let result = trace_shape_border(PositionedOutline { shape, area }, port, adjacent);
            for coordinate in [result.x, result.y] {
                assert!(coordinate.is_finite() && coordinate.fract() == 0.0);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let value = (coordinate + 1_000_000.0) as u64;
                fingerprint = (fingerprint ^ value).wrapping_mul(1_099_511_628_211);
            }
        }
    }
    // The Go oracle emits positions from shape.TraceToShapeBorder at b463ea5.
    assert_eq!(fingerprint, 0x9d5b_db2c_5846_d130);
    if let Ok(path) = std::env::var("TALA_TEST_SHAPE_ORACLE") {
        traces_live_go_oracle(&path);
    }
}

#[test]
fn outline_tracing_commits_both_ends_in_order_and_preserves_layout_on_exhaustion() {
    let outlines = [
        PositionedOutline {
            shape: ShapeOutline::Diamond,
            area: Rectangle {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
        },
        PositionedOutline {
            shape: ShapeOutline::Hexagon,
            area: Rectangle {
                x: 250.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
        },
    ];
    let original = [vec![
        Point { x: 100.0, y: 25.0 },
        Point { x: 250.0, y: 25.0 },
    ]];
    let mut after = original.clone();
    let route = [[0, 1]];
    assert_eq!(
        trace_shape_borders(&outlines, &route, &mut after, &mut 1),
        Err(Error::WorkLimit)
    );
    assert_eq!(after, original);
    trace_shape_borders(&outlines, &route, &mut after, &mut 2).unwrap();
    assert_eq!(
        after,
        [vec![
            Point { x: 76.0, y: 25.0 },
            Point { x: 262.0, y: 25.0 }
        ]]
    );
}

#[test]
fn traced_circle_routes_remain_unchanged_when_publication_is_cancelled() {
    use std::cell::Cell;

    use crate::limits::CancelReason;

    let outlines = [0.0, 300.0].map(|x| PositionedOutline {
        shape: ShapeOutline::Circle,
        area: Rectangle {
            x,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
    });
    let edges = [[0, 1], [1, 0]];
    let original = [
        vec![Point { x: 100.0, y: 25.0 }, Point { x: 300.0, y: 25.0 }],
        Vec::new(),
    ];
    let mut paths = original.clone();
    let allocation = paths[0].as_ptr();
    let polls = Cell::new(0);
    let cancelled_at_publication = || {
        polls.set(polls.get() + 1);
        (polls.get() == 2).then_some(CancelReason::Cancelled)
    };
    let mut remaining = 3;
    assert_eq!(
        trace_shape_borders_with_cancellation(
            &outlines,
            &edges,
            &mut paths,
            &mut remaining,
            Cancellation::Poll(&cancelled_at_publication),
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(remaining, 0);
    assert_eq!(polls.get(), 2);
    assert_eq!(paths, original);
    assert_eq!(paths[0].as_ptr(), allocation);

    assert_eq!(
        trace_shape_borders(&outlines, &edges, &mut paths, &mut 2),
        Err(Error::WorkLimit)
    );
    assert_eq!(paths, original);
    assert_eq!(paths[0].as_ptr(), allocation);
    trace_shape_borders(&outlines, &edges, &mut paths, &mut 3).unwrap();
    assert_ne!(paths[0], original[0], "expected a useful border trace");
    assert!(paths[1].is_empty());
    if let Ok(path) = std::env::var("TALA_TEST_TRACE_STAGE_ORACLE") {
        replays_go_shape_border_stage(&path);
    }
}

#[test]
fn shape_trace_preflight_rejects_incomplete_or_non_finite_routes() {
    let outline = PositionedOutline {
        shape: ShapeOutline::Rectangle,
        area: Rectangle {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
    };
    let port = Point { x: 0.0, y: 50.0 };
    for path in [
        vec![port],
        vec![
            port,
            Point {
                x: f64::INFINITY,
                y: 0.0,
            },
        ],
    ] {
        let mut paths = [path.clone()];
        let mut remaining = 2;
        assert_eq!(
            trace_shape_borders(&[outline], &[[0, 0]], &mut paths, &mut remaining),
            Err(Error::InvalidGraph)
        );
        assert_eq!(paths, [path]);
        assert_eq!(remaining, 2);
    }
}

fn replays_go_shape_border_stage(path: &str) {
    use std::cell::Cell;

    use crate::limits::CancelReason;

    #[derive(serde::Deserialize)]
    struct Node {
        shape: String,
        area: [f64; 4],
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        nodes: Vec<Node>,
        owners: Vec<[usize; 2]>,
        paths: Vec<Vec<Point>>,
        limit: usize,
        cancel_at: usize,
    }

    #[derive(serde::Deserialize)]
    struct Fixture {
        name: String,
        input: Input,
        paths: Vec<Vec<Point>>,
        status: String,
        work: usize,
    }

    let cases: Vec<Fixture> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(cases.len(), 10);
    for Fixture {
        name,
        input,
        paths,
        status,
        work,
    } in cases
    {
        let outlines: Vec<_> = input
            .nodes
            .iter()
            .map(|node| {
                let [x, y, width, height] = node.area;
                let shape = match node.shape.as_str() {
                    "Square" => ShapeOutline::Rectangle,
                    "Diamond" => ShapeOutline::Diamond,
                    "Hexagon" => ShapeOutline::Hexagon,
                    "Circle" => ShapeOutline::Circle,
                    "Oval" => ShapeOutline::Oval,
                    "Step" => ShapeOutline::Step,
                    shape => panic!("unexpected oracle shape {shape}"),
                };
                PositionedOutline {
                    shape,
                    area: Rectangle {
                        x,
                        y,
                        width,
                        height,
                    },
                }
            })
            .collect();
        let mut actual_routes = input.paths;
        let mut remaining = input.limit;
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
        };
        let result = trace_shape_borders_with_cancellation(
            &outlines,
            &input.owners,
            &mut actual_routes,
            &mut remaining,
            Cancellation::Poll(&cancel),
        );
        let actual_status = match result {
            Ok(()) => "ok",
            Err(Error::Cancelled) => "cancelled",
            Err(Error::WorkLimit) => "work-limit",
            Err(Error::InvalidGraph) => "invalid-graph",
            Err(error) => panic!("unexpected trace failure: {error}"),
        };
        assert_eq!(actual_status, status, "{name} status");
        assert_eq!(actual_routes, paths, "{name} paths");
        for (actual, expected) in actual_routes.iter().flatten().zip(paths.iter().flatten()) {
            assert_eq!(actual.x.to_bits(), expected.x.to_bits(), "{name} x bits");
            assert_eq!(actual.y.to_bits(), expected.y.to_bits(), "{name} y bits");
        }
        assert_eq!(input.limit - remaining, work, "{name} route-kernel work");
    }
}

#[test]
fn source_hexagon_tangent_uses_the_reference_architecture_arithmetic() {
    use crate::node_shape::D2ShapeKind;

    // The trace from regression/node_placement_shift_1, edge 17, just
    // touches the right vertex as it enters the hexagonal outline.
    let area = Rectangle {
        x: 1405.0,
        y: 2749.0,
        width: 540.0,
        height: 362.0,
    };
    let port = Point {
        x: 1945.0,
        y: 2930.0,
    };
    let adjacent = Point {
        x: 2297.0,
        y: 2477.0,
    };
    let expected = if cfg!(target_arch = "aarch64") {
        Point {
            x: 1804.0,
            y: 3111.0,
        }
    } else {
        port
    };
    assert_eq!(
        trace_d2_shape_border(D2ShapeKind::Hexagon, area, port, adjacent),
        expected
    );
}
