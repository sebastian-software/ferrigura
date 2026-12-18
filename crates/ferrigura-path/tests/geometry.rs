//! Public path bounds at numeric limits and across SVG shorthand commands.
use ferrigura_path::{Rect, bounding_box};

#[test]
fn empty_and_invalid_paths_return_zero_rect() {
    for d in ["", "   \t\n ", "L 10 20", "Z", "M", "M 10", "X 1 2"] {
        assert_eq!(bounding_box(d), Rect::default(), "d={d:?}");
    }
}

#[test]
fn streaming_handles_truncated_and_implicit_commands() {
    // Stops at first parse error while keeping prior segments.
    let r = bounding_box("M 2 3 L 10 20 L 5");
    assert_eq!(
        r,
        Rect {
            x: 2.0,
            y: 3.0,
            width: 8.0,
            height: 17.0,
        }
    );

    // Implicit line-to after M/m and close returning to subpath start.
    let r = bounding_box("M 1 2 5 6 m 10 10 -2 -4 Z h 3 v -2");
    assert_eq!(
        r,
        Rect {
            x: 1.0,
            y: 2.0,
            width: 17.0,
            height: 14.0,
        }
    );
}

#[test]
fn streaming_covers_quad_cubic_smooth_and_arc_extremas() {
    // Quadratic and smooth quadratic.
    let q = bounding_box("M 0 0 Q 50 100 100 0 T 200 0");
    assert_eq!(q.x, 0.0);
    assert_eq!(q.y, -50.0);
    assert_eq!(q.width, 200.0);
    assert_eq!(q.height, 100.0);

    // Cubic with two extrema per axis and smooth cubic.
    let c = bounding_box("M 0 0 C 0 100 100 -100 100 0 S 200 100 200 0");
    assert_eq!(c.x, 0.0);
    assert_eq!(c.width, 200.0);
    assert!(c.y < 0.0 && c.y + c.height > 0.0);

    // Degenerate arcs (zero radius, zero length, tiny sweep) and large 3-segment arc.
    assert_eq!(
        bounding_box("M 0 0 A 0 10 0 0 1 10 5"),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 5.0,
        }
    );
    assert_eq!(
        bounding_box("M 3 4 A 10 10 0 1 1 3 4"),
        Rect {
            x: 3.0,
            y: 4.0,
            width: 0.0,
            height: 0.0,
        }
    );
    // Almost-full-circle arc (> 240 degrees -> 3 conic segments) rotated by 30 degrees.
    let full = bounding_box("M 100 0 A 100 50 30 1 1 99.9 -0.1");
    assert!(full.width > 150.0 && full.height > 100.0);
}

#[test]
fn out_of_range_coordinates_stop_at_the_last_complete_segment() {
    let prefix = "M 2 3 L 10 20";
    // One exponent is out of range; the other overflows only after scaling.
    for coordinate in ["1e39", "4e38"] {
        let path = format!("{prefix} L {coordinate} 5 L 30 40");
        assert_eq!(
            bounding_box(&path),
            Rect {
                x: 2.0,
                y: 3.0,
                width: 8.0,
                height: 17.0
            },
            "{path}"
        );
    }
}

#[test]
fn almost_straight_arc_preserves_its_end_point() {
    // The chord is one unit long on a circle with a radius of ten billion units.
    // Its sweep is too small to resolve in single precision.
    assert_eq!(
        bounding_box("M 0 0 A 1e10 1e10 0 0 1 1 0 l -2 1"),
        Rect {
            x: -1.0,
            y: 0.0,
            width: 2.0,
            height: 1.0,
        }
    );
}

#[test]
fn relative_smooth_curves_reflect_the_previous_control_point() {
    // At t = 1/2 the first quadratic reaches x = 5 and the reflected one reaches x = -5.
    let pair = bounding_box("M 0 0 q 10 5 0 10 t 0 10");
    assert_eq!(
        pair,
        Rect {
            x: -5.0,
            y: 0.0,
            width: 10.0,
            height: 20.0
        }
    );

    // With both cubic controls at the same height, the peak is 3/4 of that height.
    let pair = bounding_box("M 0 0 c 0 8 10 8 10 0 s 10 -8 10 0");
    assert_eq!(
        pair,
        Rect {
            x: 0.0,
            y: -6.0,
            width: 20.0,
            height: 12.0
        }
    );
}

#[test]
fn two_half_ellipses_recover_the_bounds_in_either_direction() {
    // Opposite ends of the horizontal diameter determine the ellipse center (7, 9).
    for sweep in [0, 1] {
        let path = format!("M -6 9 A 13 5 0 0 {sweep} 20 9 A 13 5 0 0 {sweep} -6 9 Z");
        assert_eq!(
            bounding_box(&path),
            Rect {
                x: -6.0,
                y: 4.0,
                width: 26.0,
                height: 10.0
            },
            "{path}"
        );
    }
}

#[test]
fn compact_svg_number_syntax_and_exponents_parse_exact_bounds() {
    // Adjacent signs, leading plus, dot-prefixed decimals, explicit positive and zero exponents,
    // and implicit repeated line-to starting with a decimal point.
    assert_eq!(
        bounding_box("M+1-2L+5.5.25.5 2"),
        Rect {
            x: 0.5,
            y: -2.0,
            width: 5.0,
            height: 4.0,
        }
    );
    assert_eq!(
        bounding_box("M 0 0 L 1e+2 5e0"),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 5.0,
        }
    );
}

#[test]
fn malformed_numbers_and_truncated_commands_preserve_completed_prefix() {
    let expected = Rect {
        x: 2.0,
        y: 3.0,
        width: 8.0,
        height: 17.0,
    };
    let suffixes = [
        // Integer overflow without exponent, lone trailing dot, malformed exponent, EOF arc flag.
        "L 1000000000000000000000000000000000000000 0",
        "L 1. 0",
        "L . 0",
        "L 1e+ 0",
        "L 1e? 0",
        "A 5 5 0",
        // Numbers cannot repeat after close, and stray punctuation stops parsing.
        "Z 99 99",
        "! 99 99",
        // Truncation at every argument position across all command families.
        "H",
        "V",
        "C",
        "C 1 2",
        "C 1 2 3 4",
        "S",
        "S 1 2",
        "Q",
        "Q 1 2",
        "T",
        "A",
        "A 5",
        "A 5 5",
        "A 5 5 0 1",
        "A 5 5 0 1 0",
        "A 5 5 0 1 0 30",
    ];
    for suffix in suffixes {
        let path = format!("M 2 3 L 10 20 {suffix}");
        assert_eq!(bounding_box(&path), expected, "{path}");
    }
}

#[test]
fn stationary_inflection_and_extreme_curve_derivatives_stay_bounded() {
    // Subnormal quadratic derivative ratio underflows to zero without altering exact bounds.
    assert_eq!(
        bounding_box("M 0 0 Q -1e-45 0 10 0"),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 0.0,
        }
    );

    // x(t) with control points (0, 1, 0, 1) has a double derivative root at t = 1/2 (x'(t) = 3(2t-1)^2 >= 0).
    assert_eq!(
        bounding_box("M 0 0 C 1 0 0 10 1 10"),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 10.0,
        }
    );

    // Opposite-sign extreme coordinates overflow cubic discriminant and rect extent to +inf,
    // saturating width at f32::MAX without panicking or producing NaN.
    let extreme = bounding_box("M 0 0 C 3e38 0 -3e38 0 3e38 0 L -3e38 0");
    assert_eq!(extreme.x, -3e38);
    assert_eq!(extreme.width, f32::MAX);
    assert_eq!(extreme.y, 0.0);
    assert_eq!(extreme.height, 0.0);
}

#[test]
fn unit_rotated_180_and_shallow_arcs_produce_exact_geometry() {
    // Unit-radius quarter circle (rx = ry = 1) exercises identity scale short-circuits,
    // both unrotated and rotated.
    for angle in [0, 45] {
        let path = format!("M 1 0 A 1 1 {angle} 0 1 0 1");
        let rect = bounding_box(&path);
        assert!((rect.x - 0.0).abs() <= 1e-5, "{path}: {rect:?}");
        assert!((rect.y - 0.0).abs() <= 1e-5, "{path}: {rect:?}");
        assert!((rect.width - 1.0).abs() <= 1e-5, "{path}: {rect:?}");
        assert!((rect.height - 1.0).abs() <= 1e-5, "{path}: {rect:?}");
    }

    // 180-degree rotated ellipse hits diagonal matrix concatenation (sin = 0, cos = -1).
    assert_eq!(
        bounding_box("M 0 0 A 10 5 180 0 1 20 0"),
        Rect {
            x: 0.0,
            y: -5.0,
            width: 20.0,
            height: 5.0,
        }
    );

    // Shallow arc whose sweep exceeds the straight-line cutoff (pi / 1e6) while cos(theta)
    // rounds to 1.0 in f32, emitting a quadratic segment with exact endpoint preservation.
    let shallow = bounding_box("M 0 0 A 1e5 1e5 0 0 1 1 0");
    assert!(shallow.x <= 0.0 && shallow.x >= -1e-5, "{shallow:?}");
    assert!(
        shallow.x + shallow.width >= 1.0 && (shallow.width - 1.0).abs() <= 1e-5,
        "{shallow:?}"
    );
    assert!(shallow.y <= 0.0 && shallow.y >= -1e-4, "{shallow:?}");

    // Overflowing rotated chord produces non-finite scaled radii and tan(theta/2), dropping the arc cleanly.
    assert_eq!(
        bounding_box("M -3e38 0 A 10 10 45 0 1 3e38 0"),
        Rect {
            x: -3e38,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }
    );
}
