//! A line of several parts as one path. Where parts run along with each other, the line is drawn
//! once: two dashed lines over each other would look like a solid one.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::svg::number;
use crate::unified::geom::Point;
use crate::unified::path::rounded_corner;

/// The path of a line whose parts run up, down, left and right.
#[derive(Default)]
pub(super) struct Stroke {
    path: String,
    pen: Option<Point>,
    /// The straight pieces that are drawn: for each line on which they are, vertical or not, where
    /// they start and end on it, in order.
    pieces: HashMap<(bool, i64), Vec<(f64, f64)>>,
    turns: HashSet<[i64; 4]>,
}

/// Places that are closer than this are the same.
const SAME: f64 = 0.01;

impl Stroke {
    /// Adds a part, with the radius of the turn at each of its points.
    pub fn add(&mut self, points: &[(Point, f64)]) {
        let mut at: Option<Point> = None;
        for (index, &(point, radius)) in points.iter().enumerate() {
            let Some(from) = at.replace(point) else {
                continue;
            };
            let turn = points
                .get(index + 1)
                .and_then(|(next, _)| rounded_corner(points[index - 1].0, point, *next, radius));
            let Some(turn) = turn else {
                self.straight(from, point);
                continue;
            };
            self.straight(from, turn.start);
            let key = [turn.start.x, turn.start.y, turn.end.x, turn.end.y].map(key);
            if self.turns.insert(key) {
                self.move_to(turn.start);
                let _ = write!(
                    self.path,
                    "Q{},{} {},{}",
                    number(point.x),
                    number(point.y),
                    number(turn.end.x),
                    number(turn.end.y)
                );
                self.pen = Some(turn.end);
            }
            at = Some(turn.end);
        }
    }

    pub fn into_path(self) -> String {
        self.path
    }

    fn move_to(&mut self, point: Point) {
        if self.pen.is_none_or(|pen| pen.distance(point) > SAME) {
            let _ = write!(self.path, "M{},{}", number(point.x), number(point.y));
        }
    }

    /// Draws the pieces of a straight line that are not there yet.
    fn straight(&mut self, from: Point, to: Point) {
        let is_vertical = (from.x - to.x).abs() < (from.y - to.y).abs();
        let (line, start, end) = if is_vertical {
            (from.x, from.y, to.y)
        } else {
            (from.y, from.x, to.x)
        };
        let drawn = self.pieces.entry((is_vertical, key(line))).or_default();
        let (low, high) = (start.min(end), start.max(end));
        let mut open = Vec::new();
        let mut at = low;
        for &(first, last) in &*drawn {
            if first > high {
                break;
            }
            if first - at > SAME {
                open.push((at, first));
            }
            at = at.max(last);
        }
        if high - at > SAME {
            open.push((at, high));
        }
        if open.is_empty() {
            return;
        }
        let touches = |piece: &(f64, f64)| piece.0 <= high + SAME && piece.1 >= low - SAME;
        let (first, last) = drawn
            .iter()
            .filter(|piece| touches(piece))
            .fold((low, high), |all, piece| {
                (all.0.min(piece.0), all.1.max(piece.1))
            });
        drawn.retain(|piece| !touches(piece));
        let index = drawn.partition_point(|piece| piece.0 < first);
        drawn.insert(index, (first, last));

        let point = |place: f64| {
            if is_vertical {
                Point::new(line, place)
            } else {
                Point::new(place, line)
            }
        };
        if start > end {
            open.reverse();
            for piece in &mut open {
                *piece = (piece.1, piece.0);
            }
        }
        for (start, end) in open {
            let end = point(end);
            self.move_to(point(start));
            let _ = write!(self.path, "L{},{}", number(end.x), number(end.y));
            self.pen = Some(end);
        }
    }
}

fn key(place: f64) -> i64 {
    (place * 64.0).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(parts: &[&[(f64, f64)]]) -> String {
        let mut stroke = Stroke::default();
        for part in parts {
            let points: Vec<(Point, f64)> = part
                .iter()
                .map(|(x, y)| (Point::new(*x, *y), 10.0 / std::f64::consts::SQRT_2))
                .collect();
            stroke.add(&points);
        }
        stroke.into_path()
    }

    #[test]
    fn a_line_turns_with_round_corners() {
        assert_eq!(stroke(&[]), "");
        assert_eq!(stroke(&[&[(0.0, 0.0), (50.0, 0.0)]]), "M0,0L50,0");
        assert_eq!(
            stroke(&[&[(0.0, 0.0), (50.0, 0.0), (50.0, 80.0)]]),
            "M0,0L40,0Q50,0 50,10L50,80"
        );
    }

    #[test]
    fn what_two_parts_share_is_drawn_once() {
        let whole: &[(f64, f64)] = &[(0.0, 0.0), (50.0, 0.0), (50.0, 80.0)];
        assert_eq!(stroke(&[whole, whole]), stroke(&[whole]));
        // One joins the other between its turns, and one goes on over its end.
        assert_eq!(
            stroke(&[whole, &[(0.0, 40.0), (50.0, 40.0), (50.0, 80.0)]]),
            "M0,0L40,0Q50,0 50,10L50,80M0,40L40,40Q50,40 50,50"
        );
        assert_eq!(
            stroke(&[
                &[(50.0, 100.0), (50.0, 20.0)],
                &[(50.0, 0.0), (50.0, 120.0)]
            ]),
            "M50,100L50,20M50,0L50,20M50,100L50,120"
        );
        assert_eq!(
            stroke(&[
                &[(0.0, 0.0), (10.0, 0.0)],
                &[(20.0, 0.0), (30.0, 0.0)],
                &[(40.0, 0.0), (0.0, 0.0)]
            ]),
            "M0,0L10,0M20,0L30,0M40,0L30,0M20,0L10,0"
        );
    }
}
