// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;

#[test]
fn segment_stays_inside_shrink() {
    let original = Box {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 300.0,
    };
    let proposed = Box {
        height: 180.0,
        ..original
    };
    for (name, [(x1, y1), (x2, y2)], expected) in [
        ("inside candidate", [(100.0, 50.0), (100.0, 150.0)], true),
        ("outside original", [(100.0, -100.0), (200.0, -50.0)], true),
        (
            "exit unchanged side",
            [(100.0, 100.0), (100.0, -50.0)],
            true,
        ),
        (
            "cross removed strip",
            [(100.0, 100.0), (100.0, 350.0)],
            false,
        ),
        (
            "tangent at removed corner",
            [(-10.0, 310.0), (10.0, 290.0)],
            false,
        ),
        ("zero length", [(100.0, 100.0), (100.0, 100.0)], false),
        ("nonfinite", [(100.0, 100.0), (100.0, f64::INFINITY)], false),
    ] {
        let segment = [Point { x: x1, y: y1 }, Point { x: x2, y: y2 }];
        assert_eq!(
            preserves_segment(original, proposed, segment, &mut 1_000_000),
            Ok(expected),
            "{name}"
        );
    }
}

#[test]
fn clipping_preserves_every_endpoint_bearing_side() {
    let original = Box {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 300.0,
    };
    let shorter = Box {
        height: 180.0,
        ..original
    };
    let narrower = Box {
        width: 180.0,
        ..shorter
    };
    assert!(preserves_endpoint(
        original,
        shorter,
        Point { x: 100.0, y: 0.0 }
    ));
    assert!(!preserves_endpoint(
        original,
        narrower,
        Point { x: 180.0, y: 0.0 }
    ));
    assert!(!preserves_endpoint(
        original,
        shorter,
        Point { x: 0.0, y: 0.0 }
    ));
    assert!(!preserves_endpoint(
        original,
        shorter,
        Point { x: 100.0, y: 50.0 }
    ));
}

#[test]
fn clipping_preserves_rounded_descendant_route_bodies() {
    let original = Box {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 300.0,
    };
    let proposed = Box {
        height: 180.0,
        ..original
    };
    let contained = [
        (100.0, 100.0),
        (100.0, 150.0),
        (120.0, 150.0),
        (120.0, 100.0),
    ];
    let crosses_top = [(100.0, 100.0), (100.0, -50.0)];
    let crosses_bottom = [(100.0, 100.0), (100.0, 350.0)];
    let reentry = [
        (100.0, 100.0),
        (100.0, 250.0),
        (120.0, 250.0),
        (120.0, 100.0),
    ];
    let corner_hull = [(100.0, 20.0), (110.0, -5.0), (140.0, -35.0)];
    let short_corner = [
        (100.0, 100.0),
        (100.0, 130.0),
        (110.0, 130.0),
        (110.0, 100.0),
    ];
    let oversized = "1".repeat(MAX_BORDER_RADIUS_BYTES + 1);
    type Case<'a> = (&'a str, &'a [(f64, f64)], bool, Option<&'a str>, bool);
    let cases: [Case; 12] = [
        ("contained", &contained, false, None, true),
        ("unchanged exit", &crosses_top, false, None, true),
        ("removed exit", &crosses_bottom, false, None, false),
        ("reentry", &reentry, false, None, false),
        ("curved", &contained, true, None, false),
        ("rounded boundary", &corner_hull, false, None, false),
        ("short segment", &short_corner, false, None, false),
        ("square corner", &corner_hull, false, Some("0"), true),
        (
            "invalid radius",
            &crosses_top,
            false,
            Some("not-a-radius"),
            false,
        ),
        ("negative radius", &crosses_top, false, Some("-1"), false),
        ("nonfinite radius", &crosses_top, false, Some("NaN"), false),
        (
            "oversized radius",
            &crosses_top,
            false,
            Some(&oversized),
            false,
        ),
    ];
    for (name, coordinates, is_curve, radius, expected) in cases {
        let points: Vec<_> = coordinates.iter().map(|&(x, y)| Point { x, y }).collect();
        assert_eq!(
            preserves_route(
                original,
                proposed,
                &points,
                is_curve,
                radius,
                &mut 1_000_000
            ),
            Ok(expected),
            "{name}"
        );
    }
}
