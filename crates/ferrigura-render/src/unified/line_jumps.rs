//! Line hops ("jumps") where edges cross: a port of `rendering-elements/lineJump.ts` (the crossing
//! detection and the rewrite of the path) and of `applyLineJumpsToSvg`, which the ELK layout runs
//! after painting through `elk/lineHops.ts`. See `docs/diagrams/flowchart.md#edges`.
//!
//! A hop rewrites the `d` of the edge that gives way, and, for a neo edge, the dash array of its
//! style, which the reference recomputes from the new length.
//!
//! Merged edges (`crate::flowchart::merge`) are ours: the reference has none. Where they are
//! involved, two rules of our own apply on top of the port ([`apply_jumps`]): a crossing of a
//! shared line counts once, however many edges run on it, and the corners next to a hop give way
//! so that the hop is drawn whole on a straight run, clear of the bend.

use super::geom::Point;
use super::path::{
    RoundedCorner, apply_marker_offsets, d3_number, path_length, pulled_back, rounded_corner,
    rounded_corner_from_ends,
};

/// The radius of a hop, `JUMP_RADIUS` in `elk/lineHops.ts`.
pub const JUMP_RADIUS: f64 = 6.0;

/// `CORNER_JUMP_CLEARANCE`: the straight run a hop keeps from the bend next to it.
const CORNER_JUMP_CLEARANCE: f64 = 2.0;

/// `MIN_USEFUL_RADIUS_RATIO`: a hop shrunk below this share of its radius is dropped.
const MIN_USEFUL_RADIUS_RATIO: f64 = 0.6;

/// `ENDPOINT_EPSILON`: crossings this close to an end of a segment are not crossings.
const ENDPOINT_EPSILON: f64 = 1e-6;

/// Ours: the straight run a hop of a merged drawing keeps from a corner that gives way for it,
/// wider than [`CORNER_JUMP_CLEARANCE`] so that a hop next to a fork does not read as part of it.
const FORK_JUMP_CLEARANCE: f64 = 4.0;

/// Ours: how close two crossings of one segment must be to count as one.
const SAME_CROSSING: f64 = 1e-3;

/// The hop style of `elk.lineHops`: `arc` unless it is `gap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpStyle {
    /// A semicircle over the crossed edge.
    Arc,
    /// A break in the crossed edge.
    Gap,
}

/// The configuration of the hops: the radius and the style, as `applyLineJumpsToSvg` takes them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineJumpConfig {
    /// The radius of a hop before it is clamped to its room.
    pub jump_radius: f64,
    /// The style.
    pub jump_style: JumpStyle,
}

/// What the hops need of an edge: its geometry, its curve and its arrows, and its current path
/// `d` and style, which a hop may rewrite.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeGeom {
    /// The edge id.
    pub id: String,
    /// The points of the edge, as the layout left them (before the marker offsets).
    pub points: Vec<Point>,
    /// The curve after layout: `rounded` or `linear`. `None` when the curve is not a string.
    pub curve: Option<String>,
    /// The arrow at the start.
    pub arrow_type_start: String,
    /// The arrow at the end.
    pub arrow_type_end: String,
    /// The `style` the path currently has.
    pub style: String,
    /// The radius of the edge's rounded corners: the reference's, or the default rendering's.
    pub corner_radius: f64,
    /// Whether the corners next to the ends count those parts before the marker offsets
    /// ([`generate_rounded_path_from_ends`](super::path::generate_rounded_path_from_ends)), as the
    /// default rendering draws its edges.
    pub from_ends: bool,
    /// Whether the start and the end join a line that another edge draws: the path starts or stops
    /// where the corner next to that end does
    /// ([`generate_rounded_path_joined`](super::path::generate_rounded_path_joined)).
    pub joins: (bool, bool),
    /// Whether the edge runs on a line together with others: a merged edge, which takes the rules
    /// of our own (see the module documentation).
    pub merged: bool,
}

impl EdgeGeom {
    /// Whether the hops treat this edge by the rules of merged drawings.
    fn in_merged_drawing(&self) -> bool {
        self.merged || self.joins.0 || self.joins.1
    }
}

/// A place where two edges cross, with the edge that gives way (`jump_edge`) and the one it hops
/// over. Indices are positions in the slice the crossings were found in.
#[derive(Debug, Clone, PartialEq)]
pub struct Crossing {
    /// The edge that is rewritten.
    pub jump_edge: usize,
    /// The edge that is crossed.
    pub other_edge: usize,
    /// The segment of the jumping edge that holds the crossing.
    pub seg_index: usize,
    /// Where on that segment the crossing is, from 0 to 1.
    pub t: f64,
    /// The crossing point.
    pub point: Point,
}

/// The result of a hop for one edge: its new `d`, and its new style when the dash array changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Rewrite {
    /// The index of the edge in the slice the hops were applied to.
    pub index: usize,
    /// The new `d`.
    pub d: String,
    /// The new style, when a neo dash array had to be recomputed.
    pub style: Option<String>,
}

/// The segments of a polyline, as `buildSegmentList` makes them.
fn segments(points: &[Point]) -> Vec<(Point, Point)> {
    points.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// `segmentIntersection`: the crossing of two segments, or `None` when they are parallel, do not
/// meet, or meet at an end of either.
fn segment_intersection(a1: Point, a2: Point, b1: Point, b2: Point) -> Option<(Point, f64, f64)> {
    let dx_a = a2.x - a1.x;
    let dy_a = a2.y - a1.y;
    let dx_b = b2.x - b1.x;
    let dy_b = b2.y - b1.y;
    let denominator = dx_a * dy_b - dy_a * dx_b;
    if denominator == 0.0 {
        return None;
    }
    let dx = b1.x - a1.x;
    let dy = b1.y - a1.y;
    let t_a = (dx * dy_b - dy * dx_b) / denominator;
    let t_b = (dx * dy_a - dy * dx_a) / denominator;
    if t_a <= ENDPOINT_EPSILON
        || t_a >= 1.0 - ENDPOINT_EPSILON
        || t_b <= ENDPOINT_EPSILON
        || t_b >= 1.0 - ENDPOINT_EPSILON
    {
        return None;
    }
    Some((Point::new(a1.x + t_a * dx_a, a1.y + t_a * dy_a), t_a, t_b))
}

/// `isHorizontalSeg`: the segment is horizontal-dominant (ties go to horizontal).
fn is_horizontal((a, b): (Point, Point)) -> bool {
    (b.x - a.x).abs() >= (b.y - a.y).abs()
}

/// `crossingSitsInRoundedCorner`: whether a crossing lies in the stretch where a rounded edge has
/// left its polyline to round a bend.
fn crossing_sits_in_rounded_corner(edge: &EdgeGeom, seg_index: usize, t: f64) -> bool {
    if edge.curve.as_deref() != Some("rounded") {
        return false;
    }
    let points = &edge.points;
    let (Some(&a), Some(&b)) = (points.get(seg_index), points.get(seg_index + 1)) else {
        return false;
    };
    let seg_len = a.distance(b);
    let d = t * seg_len;
    let entering = if seg_index > 0 {
        rounded_corner(points[seg_index - 1], a, b, edge.corner_radius)
    } else {
        None
    };
    if let Some(corner) = entering
        && d < corner.cut_len
    {
        return true;
    }
    let leaving = if seg_index + 2 < points.len() {
        rounded_corner(a, b, points[seg_index + 2], edge.corner_radius)
    } else {
        None
    };
    leaving.is_some_and(|corner| seg_len - d < corner.cut_len)
}

/// Edge-level axis-aligned bounding box for fast pairwise rejection.
#[derive(Debug, Clone, Copy)]
enum EdgeBounds {
    Empty,
    Finite {
        min_x: f64,
        max_x: f64,
        min_y: f64,
        max_y: f64,
    },
    NonFinite,
}

impl EdgeBounds {
    fn of(points: &[Point]) -> Self {
        if points.len() < 2 {
            return Self::Empty;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &p in points {
            if !p.x.is_finite() || !p.y.is_finite() {
                return Self::NonFinite;
            }
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
        Self::Finite {
            min_x,
            max_x,
            min_y,
            max_y,
        }
    }
}

/// `findEdgeIntersections`: every crossing of every pair of edges that is not in a rounded corner.
/// For an orthogonal pair the horizontal segment jumps; otherwise the later edge does.
#[must_use]
pub fn find_edge_intersections(edges: &[EdgeGeom]) -> Vec<Crossing> {
    let bounds: Vec<EdgeBounds> = edges
        .iter()
        .map(|edge| EdgeBounds::of(&edge.points))
        .collect();
    let mut crossings = Vec::new();
    for i in 0..edges.len() {
        let bi = bounds[i];
        if matches!(bi, EdgeBounds::Empty) {
            continue;
        }
        for j in i + 1..edges.len() {
            let bj = bounds[j];
            if matches!(bj, EdgeBounds::Empty) {
                continue;
            }
            let both_finite = match (bi, bj) {
                (
                    EdgeBounds::Finite {
                        min_x: ax0,
                        max_x: ax1,
                        min_y: ay0,
                        max_y: ay1,
                    },
                    EdgeBounds::Finite {
                        min_x: bx0,
                        max_x: bx1,
                        min_y: by0,
                        max_y: by1,
                    },
                ) => {
                    if ax1 < bx0 || bx1 < ax0 || ay1 < by0 || by1 < ay0 {
                        continue;
                    }
                    true
                }
                _ => false,
            };
            for (si, &[a1, a2]) in edges[i].points.array_windows::<2>().enumerate() {
                let (ax0, ax1, ay0, ay1) = if both_finite {
                    (
                        a1.x.min(a2.x),
                        a1.x.max(a2.x),
                        a1.y.min(a2.y),
                        a1.y.max(a2.y),
                    )
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                };
                for (sj, &[b1, b2]) in edges[j].points.array_windows::<2>().enumerate() {
                    if both_finite
                        && (ax1 < b1.x.min(b2.x)
                            || b1.x.max(b2.x) < ax0
                            || ay1 < b1.y.min(b2.y)
                            || b1.y.max(b2.y) < ay0)
                    {
                        continue;
                    }
                    let seg_a = (a1, a2);
                    let seg_b = (b1, b2);
                    let Some((point, t_a, t_b)) =
                        segment_intersection(seg_a.0, seg_a.1, seg_b.0, seg_b.1)
                    else {
                        continue;
                    };
                    if crossing_sits_in_rounded_corner(&edges[i], si, t_a)
                        || crossing_sits_in_rounded_corner(&edges[j], sj, t_b)
                    {
                        continue;
                    }
                    let a_horizontal = is_horizontal(seg_a);
                    let b_horizontal = is_horizontal(seg_b);
                    let orthogonal_pair = a_horizontal != b_horizontal;
                    let jump_on_a = orthogonal_pair && a_horizontal;
                    crossings.push(if jump_on_a {
                        Crossing {
                            jump_edge: i,
                            other_edge: j,
                            seg_index: si,
                            t: t_a,
                            point,
                        }
                    } else {
                        Crossing {
                            jump_edge: j,
                            other_edge: i,
                            seg_index: sj,
                            t: t_b,
                            point,
                        }
                    });
                }
            }
        }
    }
    crossings
}

/// `fmt` and `pointToString` of `lineJump.ts`: three digits, comma between the coordinates.
fn point_text(point: Point) -> String {
    format!("{},{}", d3_number(point.x), d3_number(point.y))
}

/// `getArcSweepFlag`: the sweep that bumps a hop to the conventional side.
fn arc_sweep((a, b): (Point, Point)) -> u8 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    if dx.abs() >= dy.abs() {
        u8::from(dx >= 0.0)
    } else {
        u8::from(dy >= 0.0)
    }
}

/// A crossing on one segment, with the radius it can keep.
#[derive(Debug, Clone, Copy)]
struct JumpOnSegment {
    t: f64,
    point: Point,
    /// The distance from the start of the segment.
    d: f64,
    /// The radius, clamped to the room the segment has.
    r: f64,
}

/// `emitJump`: the path commands that hop over the crossing.
fn emit_jump(
    jump: JumpOnSegment,
    (ux, uy): (f64, f64),
    sweep: u8,
    style: JumpStyle,
) -> Vec<String> {
    let pre = Point::new(jump.point.x - ux * jump.r, jump.point.y - uy * jump.r);
    let post = Point::new(jump.point.x + ux * jump.r, jump.point.y + uy * jump.r);
    let mut out = vec![format!("L{}", point_text(pre))];
    match style {
        JumpStyle::Arc => out.push(format!(
            "A{},{} 0 0 {sweep} {}",
            d3_number(jump.r),
            d3_number(jump.r),
            point_text(post)
        )),
        JumpStyle::Gap => out.push(format!("M{}", point_text(post))),
    }
    out
}

/// The points of an edge as the rewrite reads them: the marker offsets applied to the ends.
fn offset_points(edge: &EdgeGeom) -> Vec<Point> {
    apply_marker_offsets(&edge.points, &edge.arrow_type_start, &edge.arrow_type_end)
}

/// `rewriteEdgePath`: the `d` of an edge with its hops. Rounded corners are kept (quadratics), and
/// the parts are joined with spaces, unlike `generateRoundedPath`.
#[must_use]
pub fn rewrite_edge_path(edge: &EdgeGeom, jumps: &[Crossing], config: &LineJumpConfig) -> String {
    rewrite_with_corner_limits(edge, jumps, config, &[])
}

/// A corner cut back to reach at most `limit` along each part from its bend: ours, for a corner
/// that gives way to a hop. A limit of zero or less leaves a sharp bend (a corner without length).
fn limited_corner(corner: RoundedCorner, bend: Point, limit: f64) -> RoundedCorner {
    if limit >= corner.cut_len {
        return corner;
    }
    let scale = limit.max(0.0) / corner.cut_len;
    let toward = |p: Point| {
        Point::new(
            bend.x + (p.x - bend.x) * scale,
            bend.y + (p.y - bend.y) * scale,
        )
    };
    RoundedCorner {
        start: toward(corner.start),
        end: toward(corner.end),
        cut_len: corner.cut_len * scale,
    }
}

/// How far a corner may reach from its bend so that a hop of radius `r`, `along` from the bend on
/// a straight part through it, is drawn whole and clear of the corner.
fn room_for_hop(along: f64, r: f64) -> f64 {
    along - r - FORK_JUMP_CLEARANCE
}

/// [`rewrite_edge_path`] with the corner at each index of the points reaching at most
/// `limits[index]` from its bend (missing indices are not limited). The corners of a merged edge
/// also give way to its own hops (ours).
fn rewrite_with_corner_limits(
    edge: &EdgeGeom,
    jumps: &[Crossing],
    config: &LineJumpConfig,
    limits: &[f64],
) -> String {
    if edge.points.len() < 2 {
        return String::new();
    }
    let points = offset_points(edge);
    let pulled = if edge.from_ends {
        pulled_back(&edge.points, &points)
    } else {
        (0.0, 0.0)
    };
    let rounded = edge.curve.as_deref() == Some("rounded");
    let segs = segments(&points);

    let mut by_segment: Vec<Vec<JumpOnSegment>> = vec![Vec::new(); segs.len()];
    for jump in jumps {
        let Some(&(a, b)) = segs.get(jump.seg_index) else {
            continue;
        };
        let seg_len = a.distance(b);
        by_segment[jump.seg_index].push(JumpOnSegment {
            t: jump.t,
            point: jump.point,
            d: jump.t * seg_len,
            r: config.jump_radius,
        });
    }

    let mut limits: Vec<f64> = (0..points.len())
        .map(|index| limits.get(index).copied().unwrap_or(f64::INFINITY))
        .collect();
    if rounded && edge.in_merged_drawing() {
        // The bends at both ends of a segment give way to its hops; a part another edge draws
        // takes none.
        let last = segs.len() - 1;
        for (index, (&(a, b), seg_jumps)) in segs.iter().zip(&by_segment).enumerate() {
            if (edge.joins.0 && index == 0) || (edge.joins.1 && index == last) {
                continue;
            }
            let seg_len = a.distance(b);
            for jump in seg_jumps {
                limits[index] = limits[index].min(room_for_hop(jump.d, config.jump_radius));
                limits[index + 1] =
                    limits[index + 1].min(room_for_hop(seg_len - jump.d, config.jump_radius));
            }
        }
    }
    let corner_at = |index: usize| {
        rounded_corner_from_ends(&points, index, edge.corner_radius, pulled)
            .map(|corner| limited_corner(corner, points[index], limits[index]))
    };

    let min_useful_radius = config.jump_radius * MIN_USEFUL_RADIUS_RATIO;
    // A joined end is drawn from or to the corner next to it; the part beyond is another edge's.
    let joined_corner = |join: bool, index: usize| {
        (rounded && join && index > 0 && index + 1 < points.len())
            .then(|| corner_at(index))
            .flatten()
    };
    let join_start = joined_corner(edge.joins.0, 1);
    let join_end = joined_corner(edge.joins.1, points.len().saturating_sub(2)).is_some();
    let first = join_start.map_or(points[0], |corner| corner.start);
    let mut parts = vec![format!("M{}", point_text(first))];
    for (i, (&(a, b), seg_jumps)) in segs.iter().zip(&mut by_segment).enumerate() {
        let hidden = (join_start.is_some() && i == 0) || (join_end && i + 1 == segs.len());
        if hidden {
            seg_jumps.clear();
        }
        if join_end && i + 1 == segs.len() {
            break;
        }
        let seg_len = a.distance(b);
        let (ux, uy) = if seg_len == 0.0 {
            (0.0, 0.0)
        } else {
            ((b.x - a.x) / seg_len, (b.y - a.y) / seg_len)
        };
        let sweep = arc_sweep((a, b));

        let mut consumed = 0.0;
        if rounded
            && i > 0
            && let Some(corner) = corner_at(i)
        {
            consumed = corner.cut_len;
        }

        let mut stop = seg_len;
        let mut upcoming: Option<RoundedCorner> = None;
        if rounded && i + 1 < segs.len() {
            upcoming = corner_at(i + 1);
            if let Some(corner) = upcoming {
                stop = seg_len - corner.cut_len;
            }
        }

        seg_jumps.sort_by(|x, y| x.t.total_cmp(&y.t));
        seg_jumps.retain_mut(|jump| {
            let room = (jump.d - consumed).min(stop - jump.d) - CORNER_JUMP_CLEARANCE;
            jump.r = jump.r.min(room);
            jump.r >= min_useful_radius
        });
        for k in 0..seg_jumps.len().saturating_sub(1) {
            let gap = seg_jumps[k + 1].d - seg_jumps[k].d;
            if seg_jumps[k].r + seg_jumps[k + 1].r > gap {
                let half = gap / 2.0;
                seg_jumps[k].r = seg_jumps[k].r.min(half);
                seg_jumps[k + 1].r = seg_jumps[k + 1].r.min(half);
            }
        }

        for jump in seg_jumps.iter() {
            if jump.r < min_useful_radius {
                continue;
            }
            parts.extend(emit_jump(*jump, (ux, uy), sweep, config.jump_style));
        }

        match upcoming {
            Some(corner) if rounded => {
                if !hidden {
                    parts.push(format!(
                        "L{},{}",
                        d3_number(corner.start.x),
                        d3_number(corner.start.y)
                    ));
                }
                parts.push(format!(
                    "Q{},{} {},{}",
                    d3_number(points[i + 1].x),
                    d3_number(points[i + 1].y),
                    d3_number(corner.end.x),
                    d3_number(corner.end.y)
                ));
            }
            _ => parts.push(format!("L{}", point_text(b))),
        }
    }
    parts.join(" ")
}

/// `curveSupportsLineHops`: `rounded`, `linear` and the steps take hops; the smoothing curves do
/// not. An empty curve takes them, as the reference's `!curve` test says.
#[must_use]
pub fn curve_supports_line_hops(curve: &str) -> bool {
    curve.is_empty()
        || matches!(
            curve,
            "linear" | "rounded" | "step" | "stepBefore" | "stepAfter"
        )
}

/// The points of an edge as the rendered `data-points` carries them: the points that are finite,
/// when two or more remain (JSON writes a non-finite coordinate as `null`, which is dropped).
fn rendered_points(points: &[Point]) -> Vec<Point> {
    let finite: Vec<Point> = points
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if finite.len() >= 2 {
        finite
    } else {
        points.to_vec()
    }
}

/// The dash array of a neo edge, `stroke-dasharray: 0 S L E`, read as the reference's regular
/// expression reads it: the first match of `stroke-dasharray\s*:\s*0\s+([\d.]+)\s+[\d.]+\s+([\d.]+)`.
/// Returns the captured `S` and `E`.
fn dash_ends(style: &str) -> Option<(f64, f64)> {
    let chars: Vec<char> = style.chars().collect();
    let literal: Vec<char> = "stroke-dasharray".chars().collect();
    for start in 0..chars.len() {
        if chars.len() - start < literal.len() || chars[start..start + literal.len()] != literal[..]
        {
            continue;
        }
        let mut i = start + literal.len();
        i = skip_spaces(&chars, i);
        if chars.get(i) != Some(&':') {
            continue;
        }
        i = skip_spaces(&chars, i + 1);
        if chars.get(i) != Some(&'0') {
            continue;
        }
        i += 1;
        let Some(after_zero) = spaces_end(&chars, i) else {
            continue;
        };
        let (s_token, after_s) = token(&chars, after_zero);
        let Some(after_s_space) = spaces_end(&chars, after_s) else {
            continue;
        };
        let (_, after_l) = token(&chars, after_s_space);
        if after_l == after_s_space {
            continue;
        }
        let Some(after_l_space) = spaces_end(&chars, after_l) else {
            continue;
        };
        let (e_token, _) = token(&chars, after_l_space);
        if e_token.is_empty() || s_token.is_empty() {
            continue;
        }
        return Some((parse_float(&s_token), parse_float(&e_token)));
    }
    None
}

fn skip_spaces(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The index after one or more whitespace characters, or `None` when there are none.
fn spaces_end(chars: &[char], i: usize) -> Option<usize> {
    let end = skip_spaces(chars, i);
    (end > i).then_some(end)
}

/// The maximal run of digits and dots from `i`, and the index after it.
fn token(chars: &[char], i: usize) -> (String, usize) {
    let mut end = i;
    while end < chars.len() && (chars[end].is_ascii_digit() || chars[end] == '.') {
        end += 1;
    }
    (chars[i..end].iter().collect(), end)
}

/// `parseFloat` of a run of digits and dots: the longest prefix that is a number, else NaN.
fn parse_float(text: &str) -> f64 {
    (1..=text.len())
        .rev()
        .find_map(|end| text[..end].parse::<f64>().ok())
        .unwrap_or(f64::NAN)
}

/// Rewrites the dash array of a neo style for a new path length, as `applyLineJumpsToSvg` does:
/// the `S` and `E` hidden ends are kept, the stroke between them takes the rest. The style is
/// returned with every `stroke-dasharray` replaced and `;;` runs collapsed. `None` when the style
/// has no dash array of that shape.
#[must_use]
pub fn rewrite_dash_array(style: &str, length: f64) -> Option<String> {
    let (s, e) = dash_ends(style)?;
    let on_length = (length - s - e).max(0.0);
    let dash = format!(
        "0 {} {} {}",
        super::path::js_number(s),
        super::path::js_number(on_length),
        super::path::js_number(e)
    );
    let replaced = replace_dash_declarations(style, &dash);
    Some(collapse_semicolons(&replaced))
}

/// `/stroke-dasharray\s*:[^;]*;?/g` replaced by `stroke-dasharray: <dash>;`.
fn replace_dash_declarations(style: &str, dash: &str) -> String {
    let chars: Vec<char> = style.chars().collect();
    let literal: Vec<char> = "stroke-dasharray".chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars.len() - i >= literal.len() && chars[i..i + literal.len()] == literal[..] {
            let mut j = skip_spaces(&chars, i + literal.len());
            if chars.get(j) == Some(&':') {
                j += 1;
                while j < chars.len() && chars[j] != ';' {
                    j += 1;
                }
                if j < chars.len() {
                    j += 1;
                }
                out.push_str(&format!("stroke-dasharray: {dash};"));
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `/;\s*;+/g` replaced by `;`.
fn collapse_semicolons(style: &str) -> String {
    let chars: Vec<char> = style.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ';' {
            let mut j = skip_spaces(&chars, i + 1);
            if chars.get(j) == Some(&';') {
                while j < chars.len() && chars[j] == ';' {
                    j += 1;
                }
                out.push(';');
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `applyLineJumpsToSvg` for a diagram: the crossings of all edges, and the rewritten `d` (and
/// style) of every edge that has a hop it can take. The edges that the reference leaves alone are
/// not in the result.
#[must_use]
pub fn apply_jumps(edges: &[EdgeGeom], config: &LineJumpConfig) -> Vec<Rewrite> {
    let all_finite = edges.iter().all(|edge| {
        edge.points
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite())
    });
    if all_finite {
        return apply_jumps_normalized(edges, config);
    }
    let rendered: Vec<EdgeGeom> = edges
        .iter()
        .map(|edge| EdgeGeom {
            points: rendered_points(&edge.points),
            ..edge.clone()
        })
        .collect();
    apply_jumps_normalized(&rendered, config)
}

/// Owned variant of [`apply_jumps`] that normalizes non-finite points in place without cloning the
/// edge geometries.
#[must_use]
pub(crate) fn apply_jumps_owned(mut edges: Vec<EdgeGeom>, config: &LineJumpConfig) -> Vec<Rewrite> {
    for edge in &mut edges {
        if edge
            .points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        {
            edge.points = rendered_points(&edge.points);
        }
    }
    apply_jumps_normalized(&edges, config)
}

fn apply_jumps_normalized(rendered: &[EdgeGeom], config: &LineJumpConfig) -> Vec<Rewrite> {
    let crossings = find_edge_intersections(rendered);
    if crossings.is_empty() {
        return Vec::new();
    }
    let merged = rendered.iter().any(EdgeGeom::in_merged_drawing);
    let mut jumps_by_edge: Vec<Vec<Crossing>> = vec![Vec::new(); rendered.len()];
    for crossing in crossings {
        jumps_by_edge[crossing.jump_edge].push(crossing);
    }
    if merged {
        for jumps in &mut jumps_by_edge {
            once_per_line(rendered, jumps);
        }
    }
    let limits = if merged {
        fork_limits(rendered, &jumps_by_edge, config)
    } else {
        vec![Vec::new(); rendered.len()]
    };
    let mut rewrites = Vec::new();
    for (index, ((edge, jumps), limits)) in
        rendered.iter().zip(&jumps_by_edge).zip(&limits).enumerate()
    {
        if jumps.is_empty() && limits.is_empty() {
            continue;
        }
        // The curve of an edge the layout did not route is a function in the reference, which
        // `curveSupportsLineHops` refuses; `None` here stands for that.
        match edge.curve.as_deref() {
            Some(curve) if curve_supports_line_hops(curve) => {}
            _ => continue,
        }
        let d = rewrite_with_corner_limits(edge, jumps, config, limits);
        let style =
            dash_ends(&edge.style).and_then(|_| rewrite_dash_array(&edge.style, path_length(&d)));
        rewrites.push(Rewrite { index, d, style });
    }
    rewrites
}

/// Ours: where a segment crosses a line that several merged edges run on, it crosses each of them
/// at the same point, and the port would shrink those hops to nothing (two hops share the room
/// between them). Of the crossings of one edge (`jumps`), one per point is kept where a merged
/// edge is crossed.
fn once_per_line(edges: &[EdgeGeom], jumps: &mut Vec<Crossing>) {
    let mut seen: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut index = 0;
    while index < jumps.len() {
        let crossing = &jumps[index];
        let on_segment = seen.entry(crossing.seg_index).or_default();
        let again = on_segment.iter().any(|&kept| {
            let other = &jumps[kept];
            (edges[other.other_edge].in_merged_drawing()
                || edges[crossing.other_edge].in_merged_drawing())
                && other.point.distance(crossing.point) < SAME_CROSSING
        });
        if again {
            jumps.remove(index);
        } else {
            on_segment.push(index);
            index += 1;
        }
    }
}

/// A hop as the forks see it: where it is, the direction of the segment it is cut into, and the
/// side its arc bulges to (`None` for a gap).
struct Hop {
    point: Point,
    along: (f64, f64),
    bulge: Option<(f64, f64)>,
}

impl Hop {
    /// The hop of `jump`, a crossing of `edge`, which lies inside a segment of the edge: a segment
    /// with length.
    fn of(edge: &EdgeGeom, jump: &Crossing, style: JumpStyle) -> Self {
        let (a, b) = (edge.points[jump.seg_index], edge.points[jump.seg_index + 1]);
        let length = a.distance(b);
        let along = ((b.x - a.x) / length, (b.y - a.y) / length);
        // With y pointing down, the arc of `arc_sweep` 1 bulges to the left of its direction.
        let bulge = (style == JumpStyle::Arc).then(|| {
            if arc_sweep((a, b)) == 1 {
                (along.1, -along.0)
            } else {
                (-along.1, along.0)
            }
        });
        Self {
            point: jump.point,
            along,
            bulge,
        }
    }
}

/// Ours: how far the corner at each bend of each edge may reach so that it gives way to the hops
/// next to it. A merged edge that joins a line drawn by another turns onto it at its fork; a hop
/// on that line, or over it, closer to the fork than its corner and a hop's room, cuts the
/// corner back. An edge without such a corner gets no limits (an empty list).
fn fork_limits(
    edges: &[EdgeGeom],
    jumps_by_edge: &[Vec<Crossing>],
    config: &LineJumpConfig,
) -> Vec<Vec<f64>> {
    let mut hops: Vec<Hop> = jumps_by_edge
        .iter()
        .zip(edges)
        .filter(|(_, edge)| edge.curve.as_deref().is_some_and(curve_supports_line_hops))
        .flat_map(|(jumps, edge)| {
            jumps
                .iter()
                .map(|jump| Hop::of(edge, jump, config.jump_style))
        })
        .collect();
    hops.sort_by(|a, b| a.point.x.total_cmp(&b.point.x));
    edges
        .iter()
        .map(|edge| {
            let n = edge.points.len();
            if edge.curve.as_deref() != Some("rounded") || n < 3 {
                return Vec::new();
            }
            let mut limits = vec![f64::INFINITY; n];
            let mut limited = false;
            let offset = offset_points(edge);
            let pulled = if edge.from_ends {
                pulled_back(&edge.points, &offset)
            } else {
                (0.0, 0.0)
            };
            // The fork's bend and the end of the part another edge draws.
            let forks = [(edge.joins.0, 1, 0), (edge.joins.1, n - 2, n - 1)];
            for (joined, bend_index, end_index) in forks {
                // A bend without a corner, where the part another edge draws has no length or
                // runs straight on, has nothing to give.
                let Some(corner) = joined
                    .then(|| {
                        rounded_corner_from_ends(&offset, bend_index, edge.corner_radius, pulled)
                    })
                    .flatten()
                else {
                    continue;
                };
                let bend = edge.points[bend_index];
                let end = edge.points[end_index];
                let length = bend.distance(end);
                let (ux, uy) = ((end.x - bend.x) / length, (end.y - bend.y) / length);
                // Only a hop closer to the bend than this can cut the corner back.
                let reach = corner.cut_len + config.jump_radius + FORK_JUMP_CLEARANCE;
                let first = hops.partition_point(|hop| hop.point.x < bend.x - reach);
                let last = hops.partition_point(|hop| hop.point.x <= bend.x + reach);
                for hop in &hops[first..last] {
                    let (wx, wy) = (hop.point.x - bend.x, hop.point.y - bend.y);
                    let along = wx * ux + wy * uy;
                    let across = (wx * uy - wy * ux).abs();
                    if along > 0.0 && across < SAME_CROSSING {
                        // The hop reaches toward the fork where it runs on the forked line, or
                        // where it bulges back over it; otherwise only its line does.
                        let runs_on = (hop.along.0 * ux + hop.along.1 * uy).abs() > 0.5;
                        let bulges_back =
                            hop.bulge.is_some_and(|(bx, by)| bx * ux + by * uy < -0.5);
                        let room = if runs_on || bulges_back {
                            room_for_hop(along, config.jump_radius)
                        } else {
                            along - FORK_JUMP_CLEARANCE
                        };
                        limits[bend_index] = limits[bend_index].min(room);
                        limited |= room < corner.cut_len;
                    }
                }
            }
            // A corner that keeps its whole reach needs no new path.
            if limited { limits } else { Vec::new() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn edge(id: &str, points: Vec<Point>, curve: Option<&str>) -> EdgeGeom {
        EdgeGeom {
            id: id.to_owned(),
            points,
            curve: curve.map(str::to_owned),
            arrow_type_start: "none".to_owned(),
            arrow_type_end: "none".to_owned(),
            style: String::new(),
            corner_radius: crate::unified::path::ROUNDED_RADIUS,
            from_ends: false,
            joins: (false, false),
            merged: false,
        }
    }

    /// An edge of a merged group, rounded as the default rendering rounds, whose ends join a line
    /// another edge draws as `joins`.
    fn merged(id: &str, points: Vec<Point>, joins: (bool, bool)) -> EdgeGeom {
        EdgeGeom {
            joins,
            merged: true,
            corner_radius: crate::style::EDGE_RADIUS,
            from_ends: true,
            ..edge(id, points, Some("rounded"))
        }
    }

    fn rewritten(rewrites: &[Rewrite], index: usize) -> Option<&str> {
        rewrites
            .iter()
            .find(|rewrite| rewrite.index == index)
            .map(|rewrite| rewrite.d.as_str())
    }

    /// A shared line down from (0, 0), a member that leaves it at (0, 60) to the right, and a
    /// line across at `y`, which crosses the shared line and the part of the member it shares.
    fn fork_below(y: f64, merging: bool) -> Vec<EdgeGeom> {
        let mut lead = merged("lead", vec![p(0.0, 100.0), p(0.0, 0.0)], (false, false));
        let mut member = merged(
            "member",
            vec![p(0.0, 100.0), p(0.0, 60.0), p(40.0, 60.0)],
            (true, false),
        );
        if !merging {
            for edge in [&mut lead, &mut member] {
                edge.merged = false;
                edge.joins = (false, false);
            }
        }
        let across = edge("across", vec![p(-50.0, y), p(50.0, y)], Some("linear"));
        vec![lead, member, across]
    }

    fn config(style: JumpStyle) -> LineJumpConfig {
        LineJumpConfig {
            jump_radius: JUMP_RADIUS,
            jump_style: style,
        }
    }

    #[test]
    fn a_joined_end_stops_where_its_corner_ends() {
        let mut start = edge(
            "a",
            vec![p(-40.0, 0.0), p(0.0, 0.0), p(0.0, 100.0)],
            Some("rounded"),
        );
        let mut end = edge(
            "b",
            vec![p(0.0, 0.0), p(0.0, 100.0), p(40.0, 100.0)],
            Some("rounded"),
        );
        let config = config(JumpStyle::Arc);
        assert!(rewrite_edge_path(&end, &[], &config).ends_with(" L40,100"));
        end.joins = (false, true);
        assert_eq!(
            rewrite_edge_path(&end, &[], &config),
            "M0,0 L0,92.929 Q0,100 7.071,100"
        );
        start.joins = (true, false);
        assert_eq!(
            rewrite_edge_path(&start, &[], &config),
            "M-7.071,0 Q0,0 0,7.071 L0,100"
        );
    }

    #[test]
    fn a_horizontal_edge_hops_over_a_vertical_one() {
        let mut a = edge("a", vec![p(0.0, 50.0), p(100.0, 50.0)], Some("linear"));
        a.arrow_type_end = "arrow_point".to_owned();
        let b = edge("b", vec![p(50.0, 0.0), p(50.0, 100.0)], Some("linear"));
        let crossings = find_edge_intersections(&[a.clone(), b.clone()]);
        assert_eq!(crossings.len(), 1);
        assert_eq!(crossings[0].jump_edge, 0);
        assert_eq!(crossings[0].other_edge, 1);
        assert_eq!(crossings[0].seg_index, 0);
        assert!((crossings[0].t - 0.5).abs() < 1e-12);
        assert_eq!(crossings[0].point, p(50.0, 50.0));
        let jumps = crossings;
        assert_eq!(
            rewrite_edge_path(&a, &jumps, &config(JumpStyle::Arc)),
            "M0,50 L44,50 A6,6 0 0 1 56,50 L96,50"
        );
        assert_eq!(
            rewrite_edge_path(&a, &jumps, &config(JumpStyle::Gap)),
            "M0,50 L44,50 M56,50 L96,50"
        );
    }

    #[test]
    fn a_rounded_edge_keeps_its_corner_after_the_hop() {
        let a = edge(
            "a",
            vec![p(0.0, 50.0), p(100.0, 50.0), p(100.0, 90.0)],
            Some("rounded"),
        );
        let jumps = vec![Crossing {
            jump_edge: 0,
            other_edge: 1,
            seg_index: 0,
            t: 0.5,
            point: p(50.0, 50.0),
        }];
        let mut a = a;
        a.arrow_type_end = "arrow_point".to_owned();
        assert_eq!(
            rewrite_edge_path(&a, &jumps, &config(JumpStyle::Arc)),
            "M0,50 L44,50 A6,6 0 0 1 56,50 L92.929,50 Q100,50 100,57.071 L100,86"
        );
    }

    #[test]
    fn a_crossing_too_close_to_the_start_is_dropped() {
        let a = edge("a", vec![p(0.0, 50.0), p(100.0, 50.0)], Some("linear"));
        let jumps = vec![Crossing {
            jump_edge: 0,
            other_edge: 1,
            seg_index: 0,
            t: 0.04,
            point: p(4.0, 50.0),
        }];
        assert_eq!(
            rewrite_edge_path(&a, &jumps, &config(JumpStyle::Arc)),
            "M0,50 L100,50"
        );
    }

    #[test]
    fn a_smoothing_curve_takes_no_hop() {
        assert!(curve_supports_line_hops("linear"));
        assert!(curve_supports_line_hops("rounded"));
        assert!(curve_supports_line_hops(""));
        assert!(!curve_supports_line_hops("basis"));
    }

    #[test]
    fn the_neo_dash_array_keeps_its_ends() {
        let style = "stroke-dasharray: 0 0 96 4; stroke-dashoffset: 0;;stroke:#f00";
        assert_eq!(dash_ends(style), Some((0.0, 4.0)));
        let rewritten = rewrite_dash_array(style, 100.0).expect("rewritten");
        assert_eq!(
            rewritten,
            "stroke-dasharray: 0 0 96 4; stroke-dashoffset: 0;stroke:#f00"
        );
    }

    #[test]
    fn the_dotted_dash_array_reads_the_first_pattern_value_as_the_end() {
        // The reference's regular expression captures the first `2` of the pattern as `E`, so a
        // dotted neo edge with a hop loses its dots. The port keeps that behavior.
        let style = "stroke-dasharray: 0 0 2 2 2 2 4; stroke-dashoffset: 0;";
        assert_eq!(dash_ends(style), Some((0.0, 2.0)));
    }

    #[test]
    fn a_style_without_a_dash_array_is_left_alone() {
        assert_eq!(rewrite_dash_array("stroke:#f00;;;stroke:#f00", 10.0), None);
    }

    #[test]
    fn apply_jumps_rewrites_only_the_jumping_edge() {
        let a = edge("a", vec![p(0.0, 50.0), p(100.0, 50.0)], Some("linear"));
        let b = edge("b", vec![p(50.0, 0.0), p(50.0, 100.0)], Some("linear"));
        let rewrites = apply_jumps(&[a, b], &config(JumpStyle::Arc));
        assert_eq!(rewrites.len(), 1);
        assert_eq!(rewrites[0].index, 0);
        assert_eq!(rewrites[0].d, "M0,50 L44,50 A6,6 0 0 1 56,50 L100,50");
    }

    #[test]
    fn aabb_rejection_and_bucketing_preserve_crossing_order_with_many_disjoint_edges() {
        let mut edges = Vec::new();
        for i in 0..200 {
            let offset = f64::from(i) * 200.0;
            edges.push(edge(
                &format!("h{i}"),
                vec![p(offset, 50.0), p(offset + 100.0, 50.0)],
                Some("linear"),
            ));
            edges.push(edge(
                &format!("v{i}"),
                vec![p(offset + 50.0, 0.0), p(offset + 50.0, 100.0)],
                Some("linear"),
            ));
        }
        let crossings = find_edge_intersections(&edges);
        assert_eq!(crossings.len(), 200);
        for (i, crossing) in crossings.iter().enumerate() {
            assert_eq!(crossing.jump_edge, i * 2);
            assert_eq!(crossing.other_edge, i * 2 + 1);
        }
        let rewrites = apply_jumps_owned(edges, &config(JumpStyle::Arc));
        assert_eq!(rewrites.len(), 200);
        for (i, rewrite) in rewrites.iter().enumerate() {
            assert_eq!(rewrite.index, i * 2);
        }
    }

    #[test]
    fn a_shared_line_is_crossed_once() {
        let rewrites = apply_jumps(&fork_below(85.0, true), &config(JumpStyle::Arc));
        assert_eq!(
            rewritten(&rewrites, 2),
            Some("M-50,85 L-6,85 A6,6 0 0 1 6,85 L50,85")
        );
    }

    #[test]
    fn an_edge_on_a_shared_line_is_crossed_once_with_it() {
        // An edge of its own that runs on the shared line, listed first, and the lead.
        let mut edges = fork_below(85.0, true);
        edges[1] = edge("on", vec![p(0.0, 100.0), p(0.0, 0.0)], Some("linear"));
        edges.swap(0, 1);
        let rewrites = apply_jumps(&edges, &config(JumpStyle::Arc));
        assert_eq!(
            rewritten(&rewrites, 2),
            Some("M-50,85 L-6,85 A6,6 0 0 1 6,85 L50,85")
        );
    }

    #[test]
    fn a_join_that_runs_straight_on_has_no_corner_to_give() {
        let mut edges = fork_below(75.0, true);
        edges[1].points = vec![p(0.0, 100.0), p(0.0, 60.0), p(0.0, 40.0)];
        let rewrites = apply_jumps(&edges, &config(JumpStyle::Arc));
        assert!(rewritten(&rewrites, 2).is_some_and(|d| d.contains("A6,6")));
        assert_eq!(rewritten(&rewrites, 1), None);
    }

    #[test]
    fn the_port_lets_coincident_hops_cancel_out() {
        // Without merging, two edges that overlap are crossed twice at one point, and the port
        // shares the room between the two hops until none is left.
        let rewrites = apply_jumps(&fork_below(85.0, false), &config(JumpStyle::Arc));
        assert_eq!(rewritten(&rewrites, 2), Some("M-50,85 L50,85"));
        assert_eq!(rewritten(&rewrites, 1), None);
    }

    #[test]
    fn a_fork_gives_its_corner_to_a_hop_that_bulges_back_over_it() {
        // The hop at y = 75 bulges up toward the fork at y = 60: its arc, 6, and the clearance,
        // 4, leave the corner 5 of the 15 between them.
        let rewrites = apply_jumps(&fork_below(75.0, true), &config(JumpStyle::Arc));
        assert_eq!(
            rewritten(&rewrites, 2),
            Some("M-50,75 L-6,75 A6,6 0 0 1 6,75 L50,75")
        );
        assert_eq!(rewritten(&rewrites, 1), Some("M0,65 Q0,60 5,60 L40,60"));
    }

    #[test]
    fn a_fork_far_from_the_hop_keeps_its_corner() {
        let rewrites = apply_jumps(&fork_below(90.0, true), &config(JumpStyle::Arc));
        assert!(rewritten(&rewrites, 2).is_some_and(|d| d.contains("A6,6")));
        assert_eq!(rewritten(&rewrites, 1), None);
    }

    #[test]
    fn a_fork_keeps_only_the_line_of_a_hop_that_bulges_away_clear() {
        // The member comes in along y = 40 and joins the shared line there, which runs up, so the
        // hop at y = 30 bulges away from the join: only the crossing line needs the clearance.
        let lead = merged("lead", vec![p(0.0, 0.0), p(0.0, 100.0)], (false, false));
        let member = merged(
            "member",
            vec![p(40.0, 40.0), p(0.0, 40.0), p(0.0, 0.0)],
            (false, true),
        );
        let across = edge(
            "across",
            vec![p(-50.0, 30.0), p(50.0, 30.0)],
            Some("linear"),
        );
        let rewrites = apply_jumps(&[lead, member, across], &config(JumpStyle::Arc));
        assert_eq!(rewritten(&rewrites, 1), Some("M40,40 L6,40 Q0,40 0,34"));
        let gap = apply_jumps(&fork_below(75.0, true), &config(JumpStyle::Gap));
        assert_eq!(rewritten(&gap, 1), Some("M0,71 Q0,60 11,60 L40,60"));
    }

    #[test]
    fn a_fork_gives_way_to_a_hop_on_the_line_it_shares() {
        // The lead hops on the shared line itself, 20 from the fork.
        let lead = merged("lead", vec![p(100.0, 0.0), p(0.0, 0.0)], (false, false));
        let member = merged(
            "member",
            vec![p(100.0, 0.0), p(40.0, 0.0), p(40.0, 50.0)],
            (true, false),
        );
        let down = edge("down", vec![p(60.0, -50.0), p(60.0, 50.0)], Some("linear"));
        let rewrites = apply_jumps(&[lead, member, down], &config(JumpStyle::Arc));
        assert_eq!(
            rewritten(&rewrites, 0),
            Some("M100,0 L66,0 A6,6 0 0 0 54,0 L0,0")
        );
        assert_eq!(rewritten(&rewrites, 1), Some("M50,0 Q40,0 40,10 L40,50"));
    }

    #[test]
    fn a_merged_edge_gives_its_own_corner_to_a_hop() {
        let config = config(JumpStyle::Arc);
        let turn = vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)];
        let down = edge("down", vec![p(82.0, -50.0), p(82.0, 50.0)], Some("linear"));
        // The port has no room for a hop 18 before a corner of 14.142, and drops it.
        let plain = EdgeGeom {
            merged: false,
            ..merged("plain", turn.clone(), (false, false))
        };
        let rewrites = apply_jumps(&[plain, down.clone()], &config);
        assert_eq!(
            rewritten(&rewrites, 0),
            Some("M0,0 L85.858,0 Q100,0 100,14.142 L100,100")
        );
        let lead = merged("lead", turn, (false, false));
        let rewrites = apply_jumps(&[lead, down], &config);
        assert_eq!(
            rewritten(&rewrites, 0),
            Some("M0,0 L76,0 A6,6 0 0 1 88,0 L92,0 Q100,0 100,8 L100,100")
        );
    }

    #[test]
    fn a_corner_without_room_becomes_a_sharp_bend() {
        let corner =
            rounded_corner(p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), 10.0).expect("a corner");
        assert_eq!(limited_corner(corner, p(10.0, 0.0), 100.0), corner);
        let sharp = limited_corner(corner, p(10.0, 0.0), -3.0);
        assert_eq!(sharp.start, p(10.0, 0.0));
        assert_eq!(sharp.end, p(10.0, 0.0));
        assert_eq!(sharp.cut_len, 0.0);
    }

    #[test]
    fn a_hop_bulges_up_or_to_the_right() {
        let bulge = |points: Vec<Point>, style| {
            let line = edge("line", points, Some("linear"));
            let jump = Crossing {
                jump_edge: 0,
                other_edge: 1,
                seg_index: 0,
                t: 0.5,
                point: p(0.0, 0.0),
            };
            Hop::of(&line, &jump, style).bulge
        };
        let up = Some((0.0, -1.0));
        let right = Some((1.0, 0.0));
        assert_eq!(bulge(vec![p(-1.0, 0.0), p(1.0, 0.0)], JumpStyle::Arc), up);
        let left = bulge(vec![p(1.0, 0.0), p(-1.0, 0.0)], JumpStyle::Arc).expect("a bulge");
        assert_eq!((left.0 + 0.0, left.1), (0.0, -1.0));
        assert_eq!(
            bulge(vec![p(0.0, -1.0), p(0.0, 1.0)], JumpStyle::Arc),
            right
        );
        let upward = bulge(vec![p(0.0, 1.0), p(0.0, -1.0)], JumpStyle::Arc).expect("a bulge");
        assert_eq!((upward.0, upward.1 + 0.0), (1.0, 0.0));
        assert_eq!(bulge(vec![p(-1.0, 0.0), p(1.0, 0.0)], JumpStyle::Gap), None);
    }
}
