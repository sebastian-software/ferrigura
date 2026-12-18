//! Public path bounds at numeric limits and across SVG shorthand commands.
use ferrigura_path::{Rect, bounding_box};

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
