//! The lines that several edges run on (`crate::flowchart::merge`), drawn once.
//!
//! Where each source of a line reaches each of its targets, the line forks at both ends of an
//! edge, and one path cannot draw the corners of an edge without the run between them, which
//! another edge draws already. Two strokes on one run would show: the dashes of one fill the gaps
//! of the other, and a translucent stroke darkens. So each path leaves out what an earlier path of
//! its line draws, and goes on after it with a new subpath. The points of the edge
//! (`data-points`) keep the whole route.

use std::collections::BTreeMap;

use super::data::Edge;
use super::edges::Painted;
use super::geom::Point;
use super::path::{PathGeometry, QuadraticLengths, Segment, marker_offset2};

/// How far two routes on one line may stand apart, as `crate::flowchart::merge` counts them.
const EPSILON: f64 = 0.5;

/// The shortest run that is worth a stroke of its own.
const SEAM: f64 = 0.05;

/// Leaves out of the path of each merged edge what another path of its line draws. An edge whose
/// dash array hides the stroke under its marker, counted from the ends of an unbroken path, stays
/// whole and comes first. The others follow from the longest to the shortest, so that few break.
pub(super) fn draw_once(
    edges: &[Edge],
    painted: &mut [Painted],
    geometries: &mut [PathGeometry],
    quadratics: &mut QuadraticLengths,
) {
    let mut lines: BTreeMap<usize, Vec<(bool, f64, usize)>> = BTreeMap::new();
    for (index, edge) in edges.iter().enumerate() {
        if let Some(line) = edge.line {
            let breaks = marker_offset2(&edge.arrow_type_start).is_none()
                && marker_offset2(&edge.arrow_type_end).is_none();
            let length = geometries[index].length_with(quadratics);
            lines.entry(line).or_default().push((breaks, length, index));
        }
    }
    for members in lines.values_mut() {
        members.sort_by(|a, b| {
            let longer = b.1.total_cmp(&a.1);
            a.0.cmp(&b.0).then(longer).then(a.2.cmp(&b.2))
        });
        let mut drawn: Vec<Segment> = Vec::new();
        for &(breaks, _, index) in members.iter() {
            if breaks && let Some(d) = left_to_draw(&geometries[index].segments, &drawn) {
                geometries[index] = PathGeometry::parse(&d);
                let whole = painted[index].d.replace(d);
                if geometries[index].segments.len() > 1 {
                    painted[index].whole = whole;
                }
            }
            drawn.extend_from_slice(&geometries[index].segments);
        }
    }
}

/// The `d` of a path without what `drawn` covers: its start alone where all of it is covered, and
/// `None` where none of it is.
fn left_to_draw(path: &[Segment], drawn: &[Segment]) -> Option<String> {
    let mut covered = false;
    let mut d = String::new();
    let mut pen = None;
    for &segment in path {
        match segment {
            Segment::Move(_) => {}
            Segment::Line(a, b) => {
                let left = uncovered(a, b, drawn);
                covered |= left != [(a, b)];
                for (from, to) in left {
                    push(&mut d, &mut pen, Segment::Line(from, to));
                }
            }
            curve => {
                if drawn.iter().any(|&other| same_curve(curve, other)) {
                    covered = true;
                } else {
                    push(&mut d, &mut pen, curve);
                }
            }
        }
    }
    if d.is_empty()
        && let Some(start) = path.first()
    {
        Segment::Move(start.ends().0).write(&mut d);
    }
    covered.then_some(d)
}

/// The parts of the run from `a` to `b` that no straight run of `drawn` covers.
fn uncovered(a: Point, b: Point, drawn: &[Segment]) -> Vec<(Point, Point)> {
    let run = a.distance(b);
    let mut left: Vec<(f64, f64)> = vec![(0.0, run)];
    let (x, y) = ((b.x - a.x) / run, (b.y - a.y) / run);
    let along = |p: Point| (p.x - a.x).mul_add(x, (p.y - a.y) * y);
    let off = |p: Point| (p.x - a.x).mul_add(y, -((p.y - a.y) * x)).abs();
    for segment in drawn {
        let &Segment::Line(c, d) = segment else {
            continue;
        };
        let (from, to) = (along(c).min(along(d)), along(c).max(along(d)));
        if off(c) > EPSILON || off(d) > EPSILON || to.min(run) - from.max(0.0) <= SEAM {
            continue;
        }
        left = left
            .into_iter()
            .flat_map(|(start, end)| [(start, end.min(from)), (start.max(to), end)])
            .filter(|(start, end)| end - start > SEAM)
            .collect();
    }
    let at = |t: f64| {
        if t == run {
            b
        } else {
            Point::new(t.mul_add(x, a.x), t.mul_add(y, a.y))
        }
    };
    left.into_iter()
        .map(|(from, to)| (at(from), at(to)))
        .collect()
}

/// Whether two bends, or two hops, are one, in either direction.
fn same_curve(a: Segment, b: Segment) -> bool {
    let near = |p: Point, q: Point| p.distance(q) <= EPSILON;
    let one_bend = match (a, b) {
        (Segment::Quadratic(_, a, _), Segment::Quadratic(_, b, _)) => near(a, b),
        (Segment::Arc { .. }, Segment::Arc { .. }) => true,
        _ => false,
    };
    let (a, b) = (a.ends(), b.ends());
    one_bend && ((near(a.0, b.0) && near(a.1, b.1)) || (near(a.0, b.1) && near(a.1, b.0)))
}

/// Writes a part of a path, with a new subpath where the pen is not at its start.
fn push(d: &mut String, pen: &mut Option<Point>, segment: Segment) {
    let (from, to) = segment.ends();
    if *pen != Some(from) {
        Segment::Move(from).write(d);
    }
    segment.write(d);
    *pen = Some(to);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(paths: &[&str]) -> Vec<Segment> {
        paths
            .iter()
            .flat_map(|d| PathGeometry::parse(d).segments)
            .collect()
    }

    /// What is left of `d` after `paths`.
    fn left(d: &str, paths: &[&str]) -> Option<String> {
        left_to_draw(&PathGeometry::parse(d).segments, &drawn(paths))
    }

    #[test]
    fn a_path_goes_on_after_the_run_another_draws() {
        // Two sources above, two targets below: the edges across have the bus in common and turn
        // onto it from opposite sides.
        let across = "M0,26Q0,40 14,40L86,40Q100,40 100,54";
        let back = "M100,26Q100,40 86,40L14,40Q0,40 0,54";
        assert_eq!(
            left(back, &[across]).as_deref(),
            Some("M100,26Q100,40 86,40M14,40Q0,40 0,54")
        );
        // Another edge keeps the part of the bus that is its own.
        assert_eq!(
            left("M100,26Q100,40 86,40L-50,40", &[across]).as_deref(),
            Some("M100,26Q100,40 86,40M14,40L-50,40")
        );
        // A run in the middle leaves the parts on both sides of it.
        assert_eq!(
            left("M0,40L100,40", &["M70,40L30,40"]).as_deref(),
            Some("M0,40L30,40M70,40L100,40")
        );
    }

    #[test]
    fn a_path_without_a_run_in_common_stays_as_it_is() {
        let corner = "M0,26Q0,40 14,40L86,40";
        // Across it, beside it, end to end with it, and nothing at all.
        for other in ["M50,0L50,80", "M14,41L86,41", "M86,40L120,40", ""] {
            assert_eq!(left(corner, &[other]), None, "{other}");
        }
        // Another bend between the same two points is not the same.
        assert_eq!(left("M0,26Q0,40 14,40", &["M0,26Q14,26 14,40"]), None);
    }

    #[test]
    fn a_path_that_others_draw_in_full_keeps_its_start() {
        let whole = "M0,26Q0,40 14,40L86,40Q100,40 100,54";
        let parts = ["M14,40Q0,40 0,26", "M0,40L100,40", "M100,54Q100,40 86,40"];
        assert_eq!(left(whole, &parts).as_deref(), Some("M0,26"));
        assert_eq!(
            left("M14,40L86,40", &["M0,40L100,40"]).as_deref(),
            Some("M14,40")
        );
    }

    #[test]
    fn hops_and_curves_are_left_out_or_kept_whole() {
        let hopping = "M0,40L44,40A6,6 0 0 1 56,40L100,40";
        assert_eq!(left(hopping, &[hopping]).as_deref(), Some("M0,40"));
        assert_eq!(
            left(hopping, &["M0,40L44,40"]).as_deref(),
            Some("M44,40A6,6 0 0 1 56,40L100,40")
        );
        assert_eq!(
            left("M0,0L10,0C20,0 30,10 30,20A5,5 0 1 0 40,20", &["M0,0L10,0"]).as_deref(),
            Some("M10,0C20,0 30,10 30,20A5,5 0 1 0 40,20")
        );
    }
}
