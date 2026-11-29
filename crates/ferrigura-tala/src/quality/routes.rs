// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/quality/{crossings,labels}.go.

use crate::Point;
use crate::layout_graph::geometry::source_orientation as score_orientation;

use super::{EvaluationError, PositionedEdge, Work};

pub(super) fn count_crossings(
    edges: &[PositionedEdge],
    work: &mut Work<'_>,
) -> Result<i64, EvaluationError> {
    Ok(crossings(edges, work)?.0)
}

pub(super) fn crossings(
    edges: &[PositionedEdge],
    work: &mut Work<'_>,
) -> Result<(i64, i64), EvaluationError> {
    let mut scored = 0;
    let mut interior = 0;
    for (index, edge) in edges.iter().enumerate() {
        work.step()?;
        for other in &edges[index + 1..] {
            work.step()?;
            for pair in edge.points.windows(2) {
                work.step()?;
                for other_pair in other.points.windows(2) {
                    work.step()?;
                    let (crosses, through) =
                        classify_crossing(pair[0], pair[1], other_pair[0], other_pair[1]);
                    scored += i64::from(crosses);
                    interior += i64::from(through);
                }
            }
        }
    }
    Ok((scored, interior))
}

pub(crate) fn classify_crossing(a: Point, b: Point, c: Point, d: Point) -> (bool, bool) {
    let abc = score_orientation(a, b, c);
    let abd = score_orientation(a, b, d);
    if equal_signs(abc, abd) {
        return (false, false);
    }
    let cda = score_orientation(c, d, a);
    let cdb = score_orientation(c, d, b);
    if equal_signs(cda, cdb) {
        return (false, false);
    }
    if abc != 0.0 && abd != 0.0 && cda != 0.0 && cdb != 0.0 {
        return (true, true);
    }
    let shared =
        a.x == b.x && (a.x == c.x || a.x == d.x) || a.y == b.y && (a.y == c.y || a.y == d.y);
    (!shared, false)
}

fn equal_signs(a: f64, b: f64) -> bool {
    a > 0.0 && b > 0.0 || a == 0.0 && b == 0.0 || a < 0.0 && b < 0.0
}

#[cfg(test)]
#[test]
fn crossing_uses_the_pinned_go_target_rounding_for_fractional_diagonals() {
    let start = Point {
        x: 253.0,
        y: 673.310_344_827_586_3,
    };
    let end = Point {
        x: 403.0,
        y: 709.517_241_379_310_2,
    };
    assert_eq!(
        classify_crossing(start, end, start, end),
        (cfg!(target_arch = "aarch64"), false)
    );
}

#[cfg(test)]
mod inspection_tests {
    use super::*;

    #[test]
    fn interior_crossings_distinguish_forks_from_through_crossings() {
        let point = |x, y| Point { x, y };
        let [a, b] = [point(0.0, 0.0), point(10.0, 0.0)];
        for ([c, d], expected) in [
            ([point(5.0, -10.0), point(5.0, 10.0)], true),
            ([point(1.0, -3.0), point(9.0, 3.0)], true),
            ([point(0.0, -10.0), point(0.0, 10.0)], false),
            ([point(10.0, 0.0), point(10.0, 10.0)], false),
            ([point(5.0, 0.0), point(15.0, 0.0)], false),
            ([point(25.0, -10.0), point(25.0, 10.0)], false),
        ] {
            assert_eq!(classify_crossing(a, b, c, d).1, expected);
            assert_eq!(classify_crossing(d, c, b, a).1, expected);
        }
    }
}
