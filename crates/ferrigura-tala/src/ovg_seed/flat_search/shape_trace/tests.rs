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
