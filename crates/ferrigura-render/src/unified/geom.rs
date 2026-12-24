//! Points and boxes shared by the flowchart modules. Coordinates are SVG user units, y down.

use std::fmt::{self, Write as _};

use ferrigura_jsmath::hypot;

/// A point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// The horizontal coordinate.
    pub x: f64,
    /// The vertical coordinate, growing downwards.
    pub y: f64,
}

impl Point {
    /// A point at `x`, `y`.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// The distance to another point.
    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        hypot(self.x - other.x, self.y - other.y)
    }
}

/// A measured size as the browser gives it. `getBBox` returns an `SVGRect`, whose members are
/// single-precision floats, so every size the reference takes from it is a float32 value (for
/// example the node box height 56.400001525878906 in `shape-themes/07`). Its later arithmetic is
/// double precision on those values, which is exact where the layout tests a point against a box
/// edge (`outsideNode`, `outlineAttachPoint`); a double size only comes close to the edge, and the
/// test then decides the other way.
#[must_use]
pub fn browser_f32(value: f64) -> f64 {
    f64::from(value as f32)
}

/// A coordinate of a path as the browser reads it from the `d` string: the number the reference
/// writes (the shortest decimal that reads back as the same double), parsed the way Chromium's SVG
/// parser parses it. See `svg_number`.
#[must_use]
pub fn path_coordinate_f32(value: f64) -> f64 {
    // Every integer up to 2^24 is exact in f32, and every intermediate decimal prefix in
    // `svg_number` is also an exact integer <= 2^24, so formatting and re-parsing is an identity.
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= 16_777_216.0 {
        return value;
    }
    if let Some(parsed) = ferrigura_model::value::with_plain_number_text(value, |digits| {
        f64::from(svg_number(digits))
    }) {
        return parsed;
    }
    let mut text = StackText::new();
    if write!(text, "{value}").is_ok()
        && let Ok(digits) = std::str::from_utf8(text.as_bytes())
    {
        return f64::from(svg_number(digits));
    }
    // A write that does not fit takes the heap path, so no input changes the result.
    let mut digits = String::with_capacity(32);
    let _ = write!(digits, "{value}");
    f64::from(svg_number(&digits))
}

/// The longest text `{}` gives for an `f64`. Rust writes no exponent, so the smallest subnormal
/// `-5e-324` is `-0.`, 323 zeros and a `5`: 327 bytes, the longest of all. `f64::MAX` takes 310
/// bytes and the non-finite values are shorter, so this capacity holds every value.
const STACK_TEXT_CAPACITY: usize = 328;

/// The text of a number written by `{}`, in a buffer on the stack, so that formatting a coordinate
/// takes no heap allocation. A write that does not fit fails and leaves the buffer as it was
/// before that write.
struct StackText {
    bytes: [u8; STACK_TEXT_CAPACITY],
    len: usize,
}

impl StackText {
    const fn new() -> Self {
        Self {
            bytes: [0; STACK_TEXT_CAPACITY],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl fmt::Write for StackText {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let slot = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        slot.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// The height of a sloped rectangle's outline as the browser's `getBBox` gives it, from the
/// outline's top and bottom as the browser parses them ([`path_coordinate_f32`]).
///
/// The outline runs from `-2 * bottom` to `bottom`, so its exact span is `3 * bottom`. When that
/// span is a float32 the browser returns it. When it is not, the browser returns the float32 one
/// above the nearest float32 to it. Measured in Chromium on 433 outlines of this shape (half and
/// quarter ulps of the span among them) with no exception, and on 163 exact spans unchanged. The
/// rule is measured for this shape only: for spans between unrelated coordinates the same
/// nearest-plus-one answer misses on 11 of 178 and 87 of 484 inexact spans, so other paths keep
/// the nearest float32 of their span.
#[must_use]
pub fn sloped_outline_height_f32(top: f64, bottom: f64) -> f64 {
    let exact = bottom - top;
    let nearest = exact as f32;
    if f64::from(nearest) == exact {
        return exact;
    }
    f64::from(f32::from_bits(nearest.to_bits() + 1))
}

/// Parses a decimal the way Chromium's SVG number parser does, for a decimal without an exponent.
///
/// The integer digits accumulate in single precision. The fraction digits accumulate in single
/// precision too, each digit scaled by a single-precision power of ten that is itself multiplied by
/// 0.1 at each digit, and the two parts are added in single precision. The result differs from the
/// correctly rounded float32 of the decimal, by a fraction of a float32 ulp, on values near a tie
/// between two float32 values, where the reference's border and tie tests are decided. The values
/// it is checked against are in `svg_number_matches_chromium`.
/// Precomputed `(f64::from(prev) * 0.1) as f32` powers matching Blink's iterative fractional scale.
const SVG_FRAC_SCALES: [f32; 24] = {
    let mut scales = [0.0_f32; 24];
    let mut scale = 1.0_f32;
    let mut i = 0;
    while i < scales.len() {
        scale = ((scale as f64) * 0.1) as f32;
        scales[i] = scale;
        i += 1;
    }
    scales
};

fn svg_number(text: &str) -> f32 {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (integer, fraction) = body.split_once('.').unwrap_or((body, ""));
    let mut whole = 0.0_f32;
    for digit in integer.bytes() {
        whole = ((f64::from(whole) * 10.0) as f32) + f32::from(digit - b'0');
    }
    if fraction.is_empty() {
        return if negative { -whole } else { whole };
    }
    let mut parts = 0.0_f32;
    let mut scale = 1.0_f32;
    for (idx, digit) in fraction.bytes().enumerate() {
        scale = if idx < SVG_FRAC_SCALES.len() {
            SVG_FRAC_SCALES[idx]
        } else {
            (f64::from(scale) * 0.1) as f32
        };
        if digit != b'0' {
            let term = (f64::from(digit - b'0') * f64::from(scale)) as f32;
            parts = (f64::from(parts) + f64::from(term)) as f32;
        }
    }
    let value = (f64::from(whole) + f64::from(parts)) as f32;
    if negative { -value } else { value }
}

/// A box by its top-left corner and its size, as `getBBox` returns it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BBox {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl BBox {
    /// A box from its top-left corner and size.
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The right edge.
    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    /// The bottom edge.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// The center.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Whether the box has no width or no height. `getBBox` leaves such a box out of a union, so
    /// an empty box does not move the box of a drawing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// The box as the browser's `getBBox` returns it, each value rounded to the nearest float32.
    /// See [`browser_f32`].
    #[must_use]
    pub fn browser(self) -> Self {
        Self::new(
            browser_f32(self.x),
            browser_f32(self.y),
            browser_f32(self.width),
            browser_f32(self.height),
        )
    }

    /// The smallest box that holds both boxes.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    /// The box moved by `dx`, `dy`.
    #[must_use]
    pub fn translate(self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy, self.width, self.height)
    }

    /// The box of a child moved by its `translate(dx, dy)`, as Chromium maps it into the parent's
    /// `getBBox`: the offsets are read as the SVG parser reads them, the edges are moved in float32,
    /// and the width and height are taken again from the moved edges. Chromium 156 moved the box and
    /// kept its size; since Chromium 158 the width can come out one float32 ulp apart, which the
    /// mindmap's force layout amplifies into tens of pixels.
    #[must_use]
    pub fn translate_f32(self, dx: f64, dy: f64) -> Self {
        let dx = path_coordinate_f32(dx) as f32;
        let dy = path_coordinate_f32(dy) as f32;
        let (x, y) = (self.x as f32, self.y as f32);
        let (right, bottom) = (x + self.width as f32, y + self.height as f32);
        let (left, top) = (x + dx, y + dy);
        Self::new(
            f64::from(left),
            f64::from(top),
            f64::from(right + dx - left),
            f64::from(bottom + dy - top),
        )
    }

    /// The smallest box that holds the points, or `None` for no points.
    ///
    /// The points are the coordinates the reference writes into a path's `d`, so each is taken as
    /// the browser parses it ([`path_coordinate_f32`]) before the box is measured.
    pub fn from_points(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        let mut points = points.into_iter();
        let mut bounds = PathBounds::at(points.next()?);
        for point in points {
            bounds.include(point);
        }
        Some(bounds.bbox())
    }
}

/// The box of the points of a path, each taken as the browser parses it.
#[derive(Debug, Clone, Copy)]
pub(super) struct PathBounds {
    x: PathSpan,
    y: PathSpan,
}

impl PathBounds {
    /// The box of one point.
    pub(super) fn at(point: Point) -> Self {
        Self {
            x: PathSpan::at(point.x),
            y: PathSpan::at(point.y),
        }
    }

    pub(super) fn include(&mut self, point: Point) {
        self.x.include(point.x);
        self.y.include(point.y);
    }

    pub(super) fn bbox(&self) -> BBox {
        BBox::new(
            self.x.low,
            self.y.low,
            self.x.high - self.x.low,
            self.y.high - self.y.low,
        )
    }
}

/// The least and the greatest of the coordinates of a path in one direction, as
/// [`path_coordinate_f32`] reads them.
#[derive(Debug, Clone, Copy)]
struct PathSpan {
    low: f64,
    high: f64,
    /// The coordinate read last, by its bits: a path repeats the point where two segments meet.
    last: u64,
}

impl PathSpan {
    fn at(value: f64) -> Self {
        let read = path_coordinate_f32(value);
        Self {
            low: read,
            high: read,
            last: value.to_bits(),
        }
    }

    fn include(&mut self, value: f64) {
        // Below 2^24 every digit before the point is read exactly, and the digits after it add less
        // than 2e-6 to the rounding of the sum. A coordinate farther than that inside the span
        // cannot move an end of it, so it is not read.
        let magnitude = value.abs();
        let margin = 1e-5 + magnitude * 1e-6;
        let inside =
            magnitude < 16_777_216.0 && self.low + margin < value && value < self.high - margin;
        if inside || value.to_bits() == self.last {
            return;
        }
        self.last = value.to_bits();
        let read = path_coordinate_f32(value);
        self.low = self.low.min(read);
        self.high = self.high.max(read);
    }
}

/// A node's box as the reference's intersect functions and `boundsFor` read it: the center and
/// the size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CenterBox {
    /// The horizontal center.
    pub x: f64,
    /// The vertical center.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl CenterBox {
    /// A box from its center and size.
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The center.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.x, self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_box_is_the_box_of_every_point_as_the_browser_reads_it() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1_u64 << 53) as f64
        };
        for scale in [1e-7, 1e-5, 0.01, 1.0, 300.0, 1e5, 3e7, 1e20] {
            for _ in 0..200 {
                let mut points: Vec<Point> = (0..12)
                    .map(|_| Point::new((random() - 0.5) * scale, (random() - 0.3) * scale))
                    .collect();
                // Coordinates a few float32 steps from the end of the box, and repeated ones.
                let left = points[0];
                points.extend((0..6).map(|_| {
                    Point::new(left.x * (1.0 + random() * 1e-6), left.y - random() * 1e-5)
                }));
                points.push(points[3]);
                points.push(Point::new(f64::NAN, -0.0));
                let read: Vec<Point> = points
                    .iter()
                    .map(|p| Point::new(path_coordinate_f32(p.x), path_coordinate_f32(p.y)))
                    .collect();
                let least = |of: fn(&Point) -> f64| read.iter().map(of).reduce(f64::min).unwrap();
                let most = |of: fn(&Point) -> f64| read.iter().map(of).reduce(f64::max).unwrap();
                let (x, y) = (least(|p| p.x), least(|p| p.y));
                let expected = BBox::new(x, y, most(|p| p.x) - x, most(|p| p.y) - y);
                assert_eq!(BBox::from_points(points), Some(expected));
            }
        }
    }

    #[test]
    fn the_union_holds_both_boxes() {
        let union = BBox::new(0.0, 0.0, 10.0, 10.0).union(BBox::new(-5.0, 5.0, 10.0, 20.0));
        assert_eq!(union, BBox::new(-5.0, 0.0, 15.0, 25.0));
    }

    /// The cloud node "Cloud Node" of `probes/mindmap/p10-all-shapes-classic`: the path's box and the
    /// node's `getBBox` in Chromium 158. Chromium 156 kept the width, 103.39781951904297.
    #[test]
    fn a_translated_box_takes_its_size_from_the_moved_edges() {
        let path = BBox::new(
            -8.537_737_846_374_512,
            -18.594_562_530_517_578,
            103.397_819_519_042_97,
            66.616_348_266_601_56,
        );
        assert_eq!(
            path.translate_f32(-41.210_937_5, -13.5),
            BBox::new(
                -49.748_676_300_048_83,
                -32.094_562_530_517_58,
                103.397_827_148_437_5,
                66.616_348_266_601_56,
            )
        );
    }

    /// `svg_number` against Chromium: the `getBBox` height of `M0 0 L0 <text>`, measured in Chromium
    /// for each text, so that the float32 each text becomes is the browser's.
    #[test]
    fn svg_number_matches_chromium() {
        let measured: &[(&str, f32)] = &[
            ("32.3999996185304", 32.4_f32),
            ("81.80000000000035", 81.8_f32),
            ("17.949999809265236", 17.95_f32),
            ("36.50000000000039", 36.5_f32),
            ("71.79999923706059", 71.799995_f32),
            ("14.00000000000003", 14.0_f32),
            ("107.7000045776366", 107.700005_f32),
            ("71.79999923706045", 71.799995_f32),
            ("35.899999618530025", 35.899998_f32),
            ("88.19999999999966", 88.2_f32),
            ("32.39999961853032", 32.4_f32),
            ("29.399999618530302", 29.4_f32),
            ("71.79999923706049", 71.799995_f32),
            ("81.80000000000025", 81.8_f32),
            ("88.19999999999962", 88.2_f32),
            ("71.79999923706066", 71.799995_f32),
            ("44.79999923706067", 44.8_f32),
            ("182.40000915527307", 182.40001_f32),
            ("32.39999961853027", 32.4_f32),
            ("182.40000915527312", 182.40001_f32),
            ("81.79999999999973", 81.8_f32),
            ("44.79999923706052", 44.8_f32),
            ("107.70000457763668", 107.700005_f32),
            ("139.3637778884582", 139.36378_f32),
            ("17.949999809264735", 17.95_f32),
            ("35.89999961853027", 35.899998_f32),
            ("44.79999923706055", 44.8_f32),
            ("47.79999923706055", 47.8_f32),
            ("71.79999923706055", 71.799995_f32),
        ];
        for &(text, expected) in measured {
            assert_eq!(svg_number(text), expected, "{text}");
        }
    }

    /// `path_coordinate_f32` returns what the `String` path it replaced returned, bit for bit.
    #[test]
    fn path_coordinate_matches_the_formatted_text() {
        let values = [
            0.0,
            -0.0,
            1e-320,
            -1e-320,
            f64::from_bits(1),
            1e-7,
            0.1,
            -0.1,
            1.5,
            -1.5,
            123_456.789,
            -123_456.789,
            1e21,
            1e300,
            f64::MAX,
            -f64::MAX,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for value in values {
            let expected = f64::from(svg_number(&format!("{value}")));
            // `svg_number` does not parse `NaN` or `inf` to a float, it reads their letters as
            // digits, so the expected value of a non-finite input is a number; the bits must match it.
            assert_eq!(
                path_coordinate_f32(value).to_bits(),
                expected.to_bits(),
                "{value}"
            );
        }
    }

    /// `sloped_outline_height_f32` against Chromium: the `getBBox` height of a path `M0 -2b L0 b`
    /// (and of the sloped outline of `shape-themes/01`, whose parsed top and bottom are
    /// -71.79999542236328 and 35.89999771118164). The exact span is 3b; the reference's value
    /// is the float32 above the nearest one when 3b is not a float32.
    #[test]
    fn sloped_outline_height_matches_chromium() {
        let measured: &[(f64, f64)] = &[
            // The node of shape-themes/01: 3 * 35.89999771118164 is a half ulp off a float32.
            (35.89999771118164, 107.70000457763672),
            (20.184999465942383, 60.55500411987305),
            (22.219999313354492, 66.66000366210938),
            (23.145000457763672, 69.43500518798828),
        ];
        for &(bottom, expected) in measured {
            assert_eq!(
                sloped_outline_height_f32(-2.0 * bottom, bottom),
                expected,
                "bottom {bottom}"
            );
        }
        // An exact span is the browser's, unchanged: 3 * 20 = 60.
        assert_eq!(sloped_outline_height_f32(-40.0, 20.0), 60.0);
    }

    #[test]
    fn a_box_from_points_is_tight() {
        let points = [
            Point::new(3.0, -1.0),
            Point::new(-2.0, 4.0),
            Point::new(1.0, 1.0),
        ];
        assert_eq!(
            BBox::from_points(points),
            Some(BBox::new(-2.0, -1.0, 5.0, 5.0))
        );
        assert_eq!(BBox::from_points([]), None);
    }
}
