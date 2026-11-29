use super::*;
use crate::go_rand::GoRand;

const fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

const fn body(x: f64, y: f64, width: f64, height: f64) -> Box {
    Box {
        x,
        y,
        width,
        height,
    }
}

fn bounds(area: Box) -> Bounds {
    [[area.x, area.right()], [area.y, area.bottom()]]
}

#[test]
fn box_overlap_uses_open_boundaries_and_symmetric_padding() {
    let first = body(0.0, 0.0, 10.0, 10.0);
    let cases = [
        (first, body(5.0, 5.0, 10.0, 10.0), 0.0, true),
        (first, body(2.0, 2.0, 3.0, 3.0), 0.0, true),
        (first, body(10.0, 2.0, 4.0, 4.0), 0.0, false),
        (first, body(10.0, 10.0, 4.0, 4.0), 0.0, false),
        (first, body(15.0, 3.0, 4.0, 4.0), 6.0, true),
        (first, body(15.0, 3.0, 4.0, 4.0), 5.0, false),
        (
            body(-10.0, -10.0, 5.0, 5.0),
            body(-4.0, -20.0, 5.0, 5.0),
            0.0,
            false,
        ),
    ];
    for (first, second, padding, expected) in cases {
        assert_eq!(boxes_overlap(first, second, padding), expected);
        assert_eq!(boxes_overlap(second, first, padding), expected);
        if padding == 0.0 {
            let open = first.x < second.right()
                && second.x < first.right()
                && first.y < second.bottom()
                && second.y < first.bottom();
            assert_eq!(open, expected);
        }
    }
}

#[test]
fn node_distance_is_the_shortest_closed_box_or_point_gap() {
    let first = bounds(body(0.0, 0.0, 10.0, 10.0));
    let cases = [
        (body(5.0, 5.0, 10.0, 10.0), 0.0),
        (body(10.0, 3.0, 4.0, 4.0), 0.0),
        (body(15.0, 2.0, 4.0, 4.0), 5.0),
        (body(2.0, 16.0, 4.0, 4.0), 6.0),
        (body(13.0, 14.0, 4.0, 4.0), 5.0),
    ];
    for (second, expected) in cases {
        let second = bounds(second);
        assert_eq!(bounds_distance(first, second), expected);
        assert_eq!(bounds_distance(second, first), expected);
    }
    let top_left = bounds(body(0.0, 0.0, 0.0, 0.0));
    let target_node_top_left = bounds(body(3.0, 4.0, 0.0, 0.0));
    assert_eq!(bounds_distance(top_left, target_node_top_left), 5.0);
    assert_eq!(
        bounds_distance(first, bounds(body(13.0, 14.0, 0.0, 0.0))),
        5.0
    );
    assert_eq!(
        bounds_distance(top_left, bounds(body(3.0, 4.0, 0.0, 0.0))),
        5.0
    );
}

#[test]
fn orientation_preserves_clockwise_sign_and_collinearity() {
    let start = point(0.0, 0.0);
    let end = point(2.0, 0.0);
    assert!(orientation(start, end, point(1.0, -1.0)) > 0.0);
    assert!(orientation(start, end, point(1.0, 1.0)) < 0.0);
    assert_eq!(orientation(start, end, point(5.0, 0.0)), 0.0);
}

#[test]
fn segment_intersection_is_symmetric_for_closed_endpoints_and_collinear_spans() {
    let cases = [
        (
            [(0.0, 0.0), (0.0, 100.0), (40.0, 0.0), (40.0, 100.0)],
            false,
        ),
        (
            [(0.0, 0.0), (0.0, 100.0), (0.0, 110.0), (0.0, 140.0)],
            false,
        ),
        ([(0.0, 0.0), (0.0, 100.0), (0.0, 90.0), (0.0, 140.0)], true),
        ([(0.0, 0.0), (10.0, 10.0), (5.0, 5.0), (15.0, 15.0)], true),
        ([(0.0, 0.0), (50.0, 50.0), (30.0, 0.0), (0.0, 40.0)], true),
        ([(0.0, 0.0), (50.0, 50.0), (50.0, 50.0), (70.0, 70.0)], true),
        ([(5.0, 5.0), (5.0, 5.0), (0.0, 0.0), (10.0, 10.0)], true),
        ([(5.0, 5.0), (5.0, 5.0), (6.0, 6.0), (6.0, 6.0)], false),
    ];
    for (coords, expected) in cases {
        let [a, b, c, d] = coords.map(|(x, y)| point(x, y));
        assert_eq!(segments_intersect(a, b, c, d), expected);
        assert_eq!(segments_intersect(c, d, a, b), expected);
    }
}

#[test]
fn segment_box_clipping_is_symmetric_and_distinguishes_corner_tangency() {
    let area = body(0.0, 0.0, 10.0, 10.0);
    let cases = [
        (point(-20.0, -20.0), point(0.5, 10.5), area, true),
        (point(-20.0, -20.0), point(-1.0, -1.0), area, false),
        (point(-10.0, 10.0), point(10.0, -10.0), area, false),
        (point(-10.0, -10.0), point(0.0, 0.0), area, true),
        (point(-10.0, 0.0), point(20.0, 0.0), area, true),
        (
            point(-1.0, 5.0),
            point(11.0, 5.0),
            body(10.0, 10.0, -10.0, -10.0),
            true,
        ),
    ];
    for (a, b, area, expected) in cases {
        let area = Some(bounds(area));
        assert_eq!(segment_intersects_box(Some(a), Some(b), area), expected);
        assert_eq!(segment_intersects_box(Some(b), Some(a), area), expected);
    }
    assert!(box_overlaps_line(
        area,
        point(-10.0, 10.0),
        point(10.0, -10.0),
        0.0
    ));
}

#[test]
fn route_passes_through_a_node_when_it_exits_or_crosses_the_body() {
    let area = Some(bounds(body(10.0, 10.0, 5.0, 5.0)));
    let outside = Some(point(19.0, 19.0));
    assert!(segment_intersects_box(
        Some(point(12.0, 12.0)),
        outside,
        area
    ));
    assert!(segment_intersects_box(Some(point(9.0, 9.0)), outside, area));
}

#[test]
fn segment_box_clipping_matches_seeded_legacy_special_value_cases() {
    let mut random = GoRand::new(718);
    let special = [
        f64::NAN,
        f64::NEG_INFINITY,
        f64::INFINITY,
        -0.0,
        0.0,
        f64::from_bits(1),
        -f64::from_bits(1),
        f64::MAX,
        -f64::MAX,
        -10.0,
        -1.0,
        1.0,
        10.0,
        10.0_f64.next_down(),
        10.0_f64.next_up(),
    ];
    let mut cases = 0;
    let mut hits = 0;
    let mut fingerprint = 0xcbf2_9ce4_8422_2325_u64;
    let mut check = |a: Option<Point>, b: Option<Point>, area: Option<Bounds>| {
        let actual = segment_intersects_box(a, b, area);
        let expected = legacy_segment_intersects_box(a, b, area);
        assert_eq!(actual, expected, "points {a:?} {b:?}, box {area:?}");
        cases += 1;
        hits += usize::from(actual);
        fingerprint = (fingerprint ^ u64::from(actual)).wrapping_mul(0x0100_0000_01b3);
    };
    for _ in 0..100_000 {
        let mut value = || {
            if random.int31n(2) == 0 {
                special[random.int31n(special.len())]
            } else {
                (random.float64() - 0.5) * 10_000.0
            }
        };
        let a = Some(point(value(), value()));
        let b = Some(point(value(), value()));
        let area = Some(bounds(body(value(), value(), value(), value())));
        check(a, b, area);
        check(b, a, area);
    }
    for width in special {
        for height in special {
            let area = Some(bounds(body(0.0, 0.0, width, height)));
            for first in special {
                for last in special {
                    let a = Some(point(first, -10.0));
                    let b = Some(point(last, 10.0));
                    check(a, b, area);
                    check(b, a, area);
                    check(Some(point(-10.0, first)), Some(point(10.0, last)), area);
                }
            }
        }
    }
    let point = Some(point(0.0, 0.0));
    let degenerate = Some(bounds(body(0.0, 0.0, 0.0, 0.0)));
    check(None, point, degenerate);
    check(point, None, degenerate);
    check(point, point, None);
    // A missing box and a box with no origin have the same Rust representation.
    check(point, point, None);
    // Fresh pinned Go output from the same named fixture stream.
    assert_eq!(
        (cases, hits, fingerprint),
        (351_879, 46_055, 0xc258_9de5_decd_161e)
    );
}

fn legacy_segment_intersects_box(a: Option<Point>, b: Option<Point>, area: Option<Bounds>) -> bool {
    let (Some(a), Some(b), Some([[x0, x1], [y0, y1]])) = (a, b, area) else {
        return false;
    };
    let (left, right, top, bottom) = (
        go_min(x0, x1),
        go_max(x0, x1),
        go_min(y0, y1),
        go_max(y0, y1),
    );
    if go_max(a.x, b.x) < left
        || right < go_min(a.x, b.x)
        || go_max(a.y, b.y) < top
        || bottom < go_min(a.y, b.y)
    {
        return false;
    }
    let contains = |p: Point| left <= p.x && p.x <= right && top <= p.y && p.y <= bottom;
    if contains(a) || contains(b) {
        return true;
    }
    let (mut enter, mut exit) = (0.0, 1.0);
    let mut clip_axis = |start, delta, min, max| {
        if delta == 0.0 {
            return min <= start && start <= max;
        }
        let mut one = (min - start) / delta;
        let mut two = (max - start) / delta;
        if one > two {
            std::mem::swap(&mut one, &mut two);
        }
        enter = go_max(enter, one);
        exit = go_min(exit, two);
        enter <= exit
    };
    clip_axis(a.x, b.x - a.x, left, right) && clip_axis(a.y, b.y - a.y, top, bottom) && enter < exit
}

#[test]
fn finite_positioned_boxes_match_the_source_subtraction_predicate() {
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        1e308,
        -1e308,
        f64::MAX,
        f64::from_bits(1),
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for x in values {
        for y in values {
            for width in values {
                for height in values {
                    let finite = [x, y, width, height, x + width, y + height]
                        .into_iter()
                        .fold(0.0, |sum, value| sum + std::ops::Sub::sub(value, value));
                    let expected = finite == 0.0 && width >= 0.0 && height >= 0.0;
                    assert_eq!(
                        finite_positioned_box(Some(Point { x, y }), width, height),
                        expected,
                        "x={x}, y={y}, width={width}, height={height}"
                    );
                }
            }
        }
    }
    assert!(!finite_positioned_box(None, 1.0, 1.0));
}

#[test]
fn go_extrema_return_the_source_nan_payload_and_preserve_the_infinity_exceptions() {
    let bits = if cfg!(target_arch = "aarch64") {
        0x7ff8_0000_0000_0000
    } else {
        0x7ff8_0000_0000_0001
    };
    assert_eq!(go_min(f64::NAN, 1.0).to_bits(), bits);
    assert_eq!(go_max(1.0, f64::NAN).to_bits(), bits);
    assert_eq!(go_min(f64::NAN, f64::NEG_INFINITY), f64::NEG_INFINITY);
    assert_eq!(go_max(f64::INFINITY, f64::NAN), f64::INFINITY);
    let marked = f64::from_bits(0x7ff8_0000_0000_0001);
    let signaling = f64::from_bits(0x7ff0_0000_0000_0002);
    let quiet = if cfg!(target_arch = "aarch64") {
        0x7ff8_0000_0000_0002
    } else {
        0x7ff8_0000_0000_0001
    };
    for extremum in [go_min, go_max] {
        assert_eq!(extremum(marked, f64::NAN).to_bits(), bits);
        assert_eq!(extremum(f64::NAN, marked).to_bits(), marked.to_bits());
        assert_eq!(extremum(signaling, marked).to_bits(), quiet);
        assert_eq!(extremum(marked, signaling).to_bits(), quiet);
    }
    assert_eq!(source_hypot(1.0, f64::NAN).to_bits(), marked.to_bits());
}
