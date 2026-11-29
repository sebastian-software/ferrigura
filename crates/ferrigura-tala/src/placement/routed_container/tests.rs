// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use crate::limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS};

fn packing_work() -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap()
}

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
            preserves_segment(original, proposed, segment, &mut packing_work()),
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
    type Case<'a> = (&'a str, &'a [(f64, f64)], bool, bool, Option<&'a str>, bool);
    let cases: [Case; 12] = [
        ("contained", &contained, false, false, None, true),
        ("unchanged exit", &crosses_top, true, false, None, true),
        ("removed exit", &crosses_bottom, true, false, None, false),
        ("reentry", &reentry, false, false, None, false),
        ("curved", &contained, false, true, None, false),
        ("rounded boundary", &corner_hull, true, false, None, false),
        ("short segment", &short_corner, false, false, None, false),
        ("square corner", &corner_hull, true, false, Some("0"), true),
        (
            "invalid radius",
            &crosses_top,
            true,
            false,
            Some("not-a-radius"),
            false,
        ),
        (
            "negative radius",
            &crosses_top,
            true,
            false,
            Some("-1"),
            false,
        ),
        (
            "nonfinite radius",
            &crosses_top,
            true,
            false,
            Some("NaN"),
            false,
        ),
        (
            "oversized radius",
            &crosses_top,
            true,
            false,
            Some(&oversized),
            false,
        ),
    ];
    let frame = Frame {
        original,
        proposed,
        ..frame_with_shrink()
    };
    let root_points = [Point { x: 200.0, y: 0.0 }, Point { x: 200.0, y: -80.0 }];
    for (name, coordinates, goes_outside, curved, border_radius, expected) in cases {
        let points: Vec<_> = coordinates.iter().map(|&(x, y)| Point { x, y }).collect();
        let child_route = Route {
            endpoints: [1, if goes_outside { 2 } else { 1 }],
            points: &points,
            curved,
            border_radius,
        };
        let root_route = route([0, 3], &root_points);
        let actual = choose_box(
            frame,
            &[false, true, false, false],
            &[child_route, root_route],
            &mut packing_work(),
        );
        let expected = if expected {
            BoxDecision::UseProposed
        } else {
            BoxDecision::KeepOriginal
        };
        assert_eq!(actual, Ok(expected), "{name}");
    }
}

fn frame_with_shrink() -> Frame {
    let original = Box {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 300.0,
    };
    Frame {
        node: 0,
        original,
        proposed: Box {
            height: 180.0,
            ..original
        },
        fixed_origin: false,
        supports_rectangular_shrink: true,
    }
}

fn route(endpoints: [usize; 2], points: &[Point]) -> Route<'_> {
    Route {
        endpoints,
        points,
        curved: false,
        border_radius: None,
    }
}

fn choose(frame: Frame, routes: &[Route<'_>]) -> BoxDecision {
    choose_box(frame, &[false, true, false], routes, &mut packing_work()).unwrap()
}

#[test]
fn permits_opposite_side_compaction_with_an_unchanged_attachment() {
    let mut frame = frame_with_shrink();
    frame.fixed_origin = true;
    let points = [Point { x: 100.0, y: 0.0 }, Point { x: 100.0, y: -80.0 }];
    assert_eq!(
        choose(frame, &[route([0, 2], &points)]),
        BoxDecision::UseProposed
    );
}

#[test]
fn rejects_an_attachment_that_becomes_a_corner() {
    let mut frame = frame_with_shrink();
    frame.proposed.width = 180.0;
    let points = [Point { x: 180.0, y: 0.0 }, Point { x: 180.0, y: -80.0 }];
    assert_eq!(
        choose(frame, &[route([0, 2], &points)]),
        BoxDecision::KeepOriginal
    );
}

#[test]
fn rejects_a_loop_owned_by_the_frame() {
    let points = [
        Point { x: 100.0, y: 0.0 },
        Point { x: 100.0, y: -50.0 },
        Point { x: 150.0, y: -50.0 },
        Point { x: 150.0, y: 0.0 },
    ];
    assert_eq!(
        choose(frame_with_shrink(), &[route([0, 0], &points)]),
        BoxDecision::KeepOriginal
    );
}

#[test]
fn rejects_an_attachment_from_the_frame_to_a_descendant() {
    let points = [
        Point { x: 150.0, y: 0.0 },
        Point { x: 150.0, y: 250.0 },
        Point { x: 120.0, y: 250.0 },
        Point { x: 120.0, y: 110.0 },
    ];
    assert_eq!(
        choose(frame_with_shrink(), &[route([0, 1], &points)]),
        BoxDecision::KeepOriginal
    );
}

#[test]
fn defers_descendant_only_routes_to_the_ordinary_side_constraints() {
    let points = [
        Point { x: 100.0, y: 100.0 },
        Point { x: 100.0, y: 150.0 },
        Point { x: 120.0, y: 150.0 },
        Point { x: 120.0, y: 100.0 },
    ];
    assert_eq!(
        choose(frame_with_shrink(), &[route([1, 1], &points)]),
        BoxDecision::UseSideConstraints
    );
}

#[test]
fn rejects_a_translation_for_a_fixed_frame() {
    let mut frame = frame_with_shrink();
    frame.fixed_origin = true;
    frame.proposed.y = 20.0;
    frame.proposed.height = 280.0;
    let points = [Point { x: 100.0, y: 300.0 }, Point { x: 100.0, y: 400.0 }];
    assert_eq!(
        choose(frame, &[route([0, 2], &points)]),
        BoxDecision::KeepOriginal
    );
}

#[test]
fn routed_container_uses_the_original_renderer_default_border_radius() {
    let inherited = border_radius(None).unwrap();
    assert_eq!(inherited, 10.0);
    assert_eq!(border_radius(Some("10")), Some(inherited));
    assert_eq!(border_radius(Some("0")), Some(0.0));
    println!(
        "FERRIGURA_ROUTED_CONTAINER_RADIUS {:016x}",
        inherited.to_bits()
    );
}
