// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_port_direction_filter_test.go.

use std::cell::Cell;

use super::super::connection_sweep::{BOTTOM, LEFT, RIGHT, TOP};
use super::*;
use crate::layout_graph::geometry::segment_intersects_box;
use crate::limits::CancelReason;

const DIRECTIONS: [u8; 9] = [
    TOP | LEFT,
    TOP | RIGHT,
    BOTTOM | LEFT,
    BOTTOM | RIGHT,
    TOP,
    RIGHT,
    BOTTOM,
    LEFT,
    0,
];

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn source_ovg_port_direction_filter_matches_linear_scan() {
    let bounds = [[0.0, 40.0], [0.0, 60.0]];
    let rectangle = super::super::fast_geometry::SegmentBox::new(Some(bounds));
    let ports = [
        point(0.0, 30.0),
        point(40.0, 30.0),
        point(20.0, 0.0),
        point(20.0, 60.0),
    ];
    let mut points = vec![
        point(-50.0, 30.0),
        point(90.0, 30.0),
        point(20.0, -50.0),
        point(20.0, 90.0),
        point(20.0, 30.0),
    ];
    points.extend(ports);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work =
        SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
    let mut ovg = super::super::ports::SourceOvg::new(vec![0]);
    let port_slots = ports.map(|port| ovg.add_point(port, &mut work, &mut stage).unwrap());
    let pairs = [
        Vec::new(),
        port_slots[..1].to_vec(),
        port_slots.to_vec(),
        port_slots.repeat(2),
    ];
    let mut digest = 14695981039346656037_u64;
    let mut observed = 0;
    for direction in DIRECTIONS {
        for &from in &points {
            for &to in &points {
                for selected in &pairs {
                    ovg.ports.insert(0, selected.clone());
                    let (actual, units) = ovg.segment_through_allowing_ports(
                        0,
                        rectangle,
                        Some(from),
                        Some(to),
                        direction,
                    );
                    let expected = segment_intersects_box(Some(from), Some(to), Some(bounds))
                        && !selected.iter().any(|&slot| {
                            let port = ovg.vertices[slot].point;
                            (port == from || port == to)
                                && match direction {
                                    TOP => from.x == to.x && from.y > to.y,
                                    RIGHT => from.y == to.y && from.x < to.x,
                                    BOTTOM => from.x == to.x && from.y < to.y,
                                    LEFT => from.y == to.y && from.x > to.x,
                                    _ => false,
                                }
                        });
                    assert_eq!(actual, expected);
                    for word in [u64::from(actual), units] {
                        digest = (digest ^ word).wrapping_mul(1099511628211);
                    }
                    observed += 1;
                }
            }
        }
    }
    println!("TALA_OVG_INDEX direction {observed} {digest:016x}");
}

#[test]
fn source_ovg_port_direction_filter_preserves_absent_endpoints() {
    let bounds = [[0.0, 40.0]; 2];
    let rectangle = super::super::fast_geometry::SegmentBox::new(Some(bounds));
    let ovg = super::super::ports::SourceOvg::new(vec![0]);
    let center = Some(point(20.0, 20.0));
    let mut observed = 0;
    for direction in DIRECTIONS {
        for (from, to) in [(None, None), (None, center), (center, None)] {
            assert_eq!(
                ovg.segment_through_allowing_ports(0, rectangle, from, to, direction),
                (segment_intersects_box(from, to, Some(bounds)), 0),
            );
            observed += 1;
        }
    }
    println!("TALA_OVG_INDEX absent {observed}");
}

#[test]
fn source_ovg_port_direction_filter_checks_cancellation() {
    let cancelled = Cell::new(false);
    let poll = || cancelled.get().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Poll(&poll);
    let mut stage = SourceRouteGuard::new(cancellation, u64::MAX).unwrap();
    let mut work = SourceOvgBuild::without_stage(cancellation, OvgBuildLimits::default()).unwrap();
    let rectangle = super::super::fast_geometry::SegmentBox::new(Some([[0.0, 40.0]; 2]));
    let mut ovg = super::super::ports::SourceOvg::new(vec![0]);
    let port = ovg
        .add_point(point(0.0, 20.0), &mut work, &mut stage)
        .unwrap();
    ovg.ports.insert(0, vec![port]);
    cancelled.set(true);
    for direction in [0, RIGHT] {
        let (_, counted) = ovg.segment_through_allowing_ports(
            0,
            rectangle,
            Some(point(-50.0, 20.0)),
            Some(point(90.0, 20.0)),
            direction,
        );
        // Counted segments are pure. The connection sweep's pair step (and
        // the boundary sweep's own point step) is charged before mutation.
        assert_eq!(
            work.step_many(&mut stage, 1 + counted),
            Err(Error::Cancelled)
        );
    }
    assert!(ovg.edges.is_empty());
    println!("TALA_OVG_INDEX direction_cancel 2");
}
