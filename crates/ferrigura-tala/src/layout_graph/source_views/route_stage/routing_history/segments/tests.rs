// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_edge_set_index_test.go.

use std::cell::Cell;

use super::super::super::{
    SourceRouteGuard,
    route_search_work::{RouteLimit, SourceRouteSearchBudget, SourceRouteSearchWork},
};
use super::*;
use crate::Point;
use crate::go_rand::fixture_pcg::GoFixturePcg;
use crate::limits::{CancelReason, Cancellation};

fn segment([x, y]: [f64; 2], [a, b]: [f64; 2]) -> Segment {
    Segment {
        from: Point { x, y },
        to: Point { x: a, y: b },
    }
}

fn indexed(segments: impl IntoIterator<Item = Segment>) -> RouteSegments {
    let mut index = RouteSegments::default();
    let mut setup = SourceRouteSearchWork::new(u64::MAX, Cancellation::None, None).unwrap();
    for (i, segment) in segments.into_iter().enumerate() {
        let identity = [VertexIdentity::Ovg(2 * i), VertexIdentity::Ovg(2 * i + 1)];
        assert_eq!(index.add(identity, segment, &mut setup), Ok(true));
    }
    index
}

fn sparse(transpose: bool) -> (RouteSegments, Segment) {
    let make = |mut a: [f64; 2], mut b: [f64; 2]| {
        if transpose {
            a.swap(0, 1);
            b.swap(0, 1);
        }
        segment(a, b)
    };
    let index = indexed((0..512).map(|i| make([f64::from(i), 10.0], [f64::from(i), 20.0])));
    let x = 512.0 - 2.75;
    (index, make([x, 15.0], [x + 1.0, 15.0]))
}

#[test]
fn source_indexed_crossing_preserves_both_sparse_scan_directions() {
    let signal = || None;
    for transpose in [false, true] {
        let (index, query) = sparse(transpose);
        let mut guard =
            SourceRouteSearchWork::new(1000, Cancellation::Signal(&signal), None).unwrap();
        assert_eq!(index.intersects(query, &mut guard), Ok(true));
        assert_eq!(guard.used(), 512, "transpose={transpose}");
        let mut guard =
            SourceRouteSearchWork::new(100, Cancellation::Signal(&signal), None).unwrap();
        assert_eq!(index.intersects(query, &mut guard), Err(Error::WorkLimit));
        assert_eq!(guard.used(), 100, "transpose={transpose}");
        assert_eq!(guard.limit_refused(), Some(RouteLimit::Flavor));
    }
}

#[test]
fn source_indexed_crossing_stops_at_shared_stage_budget_during_skipped_prefix() {
    let (index, query) = sparse(false);
    let signal = || None;
    let context = Cancellation::Signal(&signal);
    let mut stage = SourceRouteGuard::new(context, 100).unwrap();
    let budget = SourceRouteSearchBudget::new(&mut stage);
    let mut search = SourceRouteSearchWork::new(1000, context, Some(&budget)).unwrap();
    assert_eq!(index.intersects(query, &mut search), Err(Error::WorkLimit));
    assert_eq!(search.limit_refused(), Some(RouteLimit::Aggregate));
    assert_eq!(search.used(), 101);
    assert_eq!(stage.used(), 100);
    assert!(stage.limit_refused());
}

#[test]
fn source_indexed_crossing_polls_err_only_context_during_skipped_prefix() {
    let (index, query) = sparse(false);
    let polls = Cell::new(0);
    let check = || {
        let next = polls.get() + 1;
        polls.set(next);
        (next > 10).then_some(CancelReason::Cancelled)
    };
    let mut search = SourceRouteSearchWork::new(1000, Cancellation::Poll(&check), None).unwrap();
    assert_eq!(index.intersects(query, &mut search), Err(Error::Cancelled));
    assert_eq!(search.limit_refused(), None);
    assert_eq!(search.used(), 9);
    assert_eq!(polls.get(), 11);
}

#[test]
fn source_indexed_crossings_match_original_seeded_scan() {
    let mut random = GoFixturePcg::new(143, 731);
    let history = (0..200)
        .map(|_| {
            let x = random.below(100) - 50.25;
            let y = random.below(100) - 50.25;
            let length = random.below(15) + 1.0;
            if random.below(2) == 0.0 {
                segment([x, y], [x + length, y])
            } else {
                segment([x, y], [x, y + length])
            }
        })
        .collect::<Vec<_>>();
    let index = indexed(history.iter().copied());
    let mut work = SourceRouteSearchWork::new(u64::MAX, Cancellation::None, None).unwrap();
    let mut digest = 0xcbf29ce484222325_u64;
    for case in 0..2000 {
        let x = random.below(140) - 70.25;
        let y = random.below(140) - 70.25;
        let mut length = random.below(31) - 15.0;
        if length == 0.0 {
            length = 0.5;
        }
        let query = if random.below(2) == 0.0 {
            segment([x, y], [x, y + length])
        } else {
            segment([x, y], [x + length, y])
        };
        let expected = history.iter().any(|&existing| crosses(query, existing));
        let actual = index.intersects(query, &mut work).unwrap();
        assert_eq!(actual, expected, "probe {case}");
        digest = (digest ^ u64::from(actual)).wrapping_mul(0x00000100000001b3);
    }
    let expected = std::env::var("TALA_TEST_INDEXED_CROSSINGS_DIGEST")
        .unwrap_or_else(|_| "6c19bc19eaf00d82".to_owned());
    assert_eq!(format!("{digest:016x}"), expected);
}

fn crosses(query: Segment, existing: Segment) -> bool {
    if query.shares_point(existing) {
        return false;
    }
    let query_direction = query.direction().unwrap();
    let existing_direction = existing.direction().unwrap();
    if query_direction == existing_direction {
        let (axis, min, max) = ordered(query, query_direction);
        let (existing_axis, start, end) = ordered(existing, existing_direction);
        axis == existing_axis && min.max(start) < max.min(end)
    } else {
        source_segments_intersect(query.from, query.to, existing.from, existing.to)
    }
}
