//! Edges: a port of `insertEdge`, `insertEdgeLabel` and the label placement in
//! `packages/mermaid/src/rendering-util/rendering-elements/edges.js`, with `edgeMarker.ts`,
//! `utils/lineWithOffset.ts` and the line hops of `lineJump.ts` and `elk/lineHops.ts`. See
//! `docs/diagrams/flowchart.md#edges`.
//!
//! The path `d` of a routed edge is `rounded`: `generateRoundedPath` over the points with the
//! marker offsets. The other curves come from d3's line with the marker accessors, as the
//! reference draws a straight fallback edge. Node clipping is off for ELK (`skipIntersect`).

use base64::Engine as _;
use ferrigura_model::value::{Value, push_number_text};

use super::Section;
use super::data::{Edge, LayoutData};
use super::geom::{BBox, Point};
use super::label::{self, Anchor, LabelLayout, LabelSpec};
use super::line_jumps::{self, EdgeGeom, JUMP_RADIUS, JumpStyle, LineJumpConfig};
use super::markers::{self, Kind};
use super::path::{
    Curve, PathGeometry, QuadraticLengths, apply_marker_offsets, cubic_route_path, curve_path,
    fix_corners, js_number, line_with_offset, marker_offset2,
};
use crate::RenderError;
use crate::svg::{escape, escape_into};

/// A painted edge path.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgePath {
    /// The edge id.
    pub id: String,
    /// The `<path>` element.
    pub svg: String,
    /// The box of the path's geometry, as `getBBox` gives it (no stroke, no markers).
    pub bbox: BBox,
    /// The copies of the markers that this edge's stroke color needs, which the SVG carries next
    /// to the markers of the diagram. Only the first edge of a color carries a copy.
    pub markers: String,
}

/// A painted edge label.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeLabel {
    /// The `<g class="edgeLabel">` element, positioned.
    pub svg: String,
    /// Its box in absolute coordinates.
    pub bbox: BBox,
}

/// `ARROW_MAP` of `elk/render.ts`: the start and end arrows of an edge type, for an edge whose
/// render data does not set them.
fn arrow_map(edge_type: &str) -> (&'static str, &'static str) {
    match edge_type {
        "arrow_cross" => ("none", "arrow_cross"),
        "double_arrow_cross" => ("arrow_cross", "arrow_cross"),
        "arrow_point" => ("none", "arrow_point"),
        "double_arrow_point" => ("arrow_point", "arrow_point"),
        "arrow_circle" => ("none", "arrow_circle"),
        "double_arrow_circle" => ("arrow_circle", "arrow_circle"),
        _ => ("none", "none"),
    }
}

/// `lineBreakRegex` of `diagrams/common/common.ts` (`/<\/?br\s*\/?>/gi`), replaced by a newline.
fn replace_line_breaks(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = line_break_at(&chars, i) {
            out.push('\n');
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// The end of a `<br>`, `</br>`, `<br/>` or `<br />` tag at `start`, matched without regard to case.
fn line_break_at(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    if chars.get(i) != Some(&'<') {
        return None;
    }
    i += 1;
    if chars.get(i) == Some(&'/') {
        i += 1;
    }
    let tag = ['b', 'r'];
    for expected in tag {
        if !chars
            .get(i)
            .is_some_and(|c| c.eq_ignore_ascii_case(&expected))
        {
            return None;
        }
        i += 1;
    }
    while chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    if chars.get(i) == Some(&'/') {
        i += 1;
    }
    (chars.get(i) == Some(&'>')).then_some(i + 1)
}

/// Sets what the reference's `applyElkEdgeRenderData` sets on every edge before layout: the arrow
/// types, the stroke, the arrowhead, and the label with `<br>` as a newline.
///
/// The curve is a d3 factory in the reference (`interpolateToCurve`), which the paint does not
/// read as a name. It is `None` here, and the paint then takes `flowchart.curve` (as
/// `resolveEdgeCurveType` does for a function); the layout sets `rounded` or `linear` for every
/// edge it routes.
pub fn prepare(data: &mut LayoutData) {
    for edge in &mut data.edges {
        if edge.arrowhead.is_none() {
            let arrowhead = if edge.edge_type == "arrow_open" {
                "none"
            } else {
                "normal"
            };
            edge.arrowhead = Some(arrowhead.to_owned());
        }
        let (start, end) = arrow_map(&edge.edge_type);
        if edge.arrow_type_start.is_empty() {
            edge.arrow_type_start = start.to_owned();
        }
        if edge.arrow_type_end.is_empty() {
            edge.arrow_type_end = end.to_owned();
        }
        // `computeStroke` with no stroke: the thickness and the pattern of a plain link.
        if edge.thickness.is_empty() {
            edge.thickness = "normal".to_owned();
        }
        if edge.pattern.is_empty() {
            edge.pattern = "solid".to_owned();
        }
        if edge.arrowhead_style.is_empty() {
            edge.arrowhead_style = "fill: #333".to_owned();
        }
        edge.curve = None;
        edge.label = replace_line_breaks(&edge.label);
    }
}

/// `isLabelStyle` of `shapes/handDrawnShapeStyles.ts`: the declarations that style the label.
fn is_label_style(key: &str) -> bool {
    matches!(
        key,
        "color"
            | "font-size"
            | "font-family"
            | "font-weight"
            | "font-style"
            | "text-decoration"
            | "text-align"
            | "text-transform"
            | "line-height"
            | "letter-spacing"
            | "word-spacing"
            | "text-shadow"
            | "text-overflow"
            | "white-space"
            | "word-wrap"
            | "word-break"
            | "overflow-wrap"
            | "hyphens"
    )
}

/// `styles2String(edge).labelStyles`: the label declarations of the edge, from its compiled class
/// styles and its label style, each as `key:value !important`, joined with `;`. Later values of a
/// key replace earlier ones and keep their place (`styles2Map`).
fn label_style_text(edge: &Edge) -> String {
    let mut map: Vec<(&str, &str)> = Vec::new();
    for style in edge
        .css_compiled_styles
        .iter()
        .chain(edge.label_style.iter())
    {
        let mut parts = style.split(':');
        let key = parts.next().unwrap_or("").trim();
        let value = parts.next().unwrap_or("").trim();
        match map.iter_mut().find(|(existing, _)| *existing == key) {
            Some(entry) => entry.1 = value,
            None => map.push((key, value)),
        }
    }
    let mut out = String::new();
    for (key, value) in map {
        if is_label_style(key) {
            if !out.is_empty() {
                out.push(';');
            }
            out.push_str(key);
            out.push(':');
            out.push_str(value);
            out.push_str(" !important");
        }
    }
    out
}

/// The styles `createText` gives the background rectangle and the text of an edge label
/// (`createText.ts` 391-409): the label style without its `stroke`, `stroke-width` and `fill`
/// declarations, with `background:` read as `fill:` for the rectangle and `color:` read as `fill:`
/// for the text.
fn edge_label_styles(style: &str) -> (String, String) {
    let stripped = ["stroke:", "stroke-width:", "fill:"]
        .iter()
        .fold(style.to_owned(), |style, name| {
            without_declarations(&style, name)
        });
    (
        stripped.replace("background:", "fill:"),
        stripped.replace("color:", "fill:"),
    )
}

/// `style.replace(/<name>[^;]+;?/g, '')`: every `name` followed by a value, with the semicolon
/// after it, removed. A `name` without a value stays.
fn without_declarations(style: &str, name: &str) -> String {
    let mut out = String::with_capacity(style.len());
    let mut rest = style;
    while let Some(at) = rest.find(name) {
        let after = &rest[at + name.len()..];
        let value = after.find(';').unwrap_or(after.len());
        if value == 0 {
            // `[^;]+` needs a character: the name stays, and the search goes on after it.
            out.push_str(&rest[..at + name.len()]);
            rest = after;
        } else {
            out.push_str(&rest[..at]);
            rest = after[value..].strip_prefix(';').unwrap_or(&after[value..]);
        }
    }
    out.push_str(rest);
    out
}

/// The `data-points` of an edge's path: `btoa(JSON.stringify(points))` (`edges.js` 705), the
/// points as `[{"x":…,"y":…},…]` in base64, with `null` for a number that JSON cannot hold.
#[must_use]
pub fn data_points(points: &[Point]) -> String {
    let push_number = |json: &mut String, value: f64| {
        if value.is_finite() {
            push_number_text(json, value);
        } else {
            json.push_str("null");
        }
    };
    let mut json = String::with_capacity(points.len() * 28 + 2);
    json.push('[');
    for (index, point) in points.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str("{\"x\":");
        push_number(&mut json, point.x);
        json.push_str(",\"y\":");
        push_number(&mut json, point.y);
        json.push('}');
    }
    json.push(']');
    base64::engine::general_purpose::STANDARD.encode(json)
}

/// The declarations of a label style string, as the label layout reads them.
fn declarations(style: &str) -> Vec<String> {
    style
        .split(';')
        .map(str::trim)
        .filter(|declaration| !declaration.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Lays out an edge's label as `insertEdgeLabel` does when it measures it: wrapped at 200 pixels,
/// with a background, in `font_size`, the theme's `fontSize` that the root rule of the SVG sets
/// and every label inherits. The caller stores the size on the edge before layout (see
/// [`label_size`]). `None` for an edge without a label. Words are not broken inside
/// ([`label::layout_keeping_words`]).
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn label(
    edge: &Edge,
    font_size: f64,
    fonts: &crate::fonts::FontContext,
) -> Result<Option<LabelLayout>, RenderError> {
    label_wrapped(edge, font_size, fonts, 200.0)
}

/// Lays out an edge's label as [`label()`] does, wrapped at `width` instead of 200 pixels. The
/// default rendering wraps the label of twins narrower where that keeps it within the sides of
/// their nodes (`unified/size_classes.rs`).
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn label_wrapped(
    edge: &Edge,
    font_size: f64,
    fonts: &crate::fonts::FontContext,
    width: f64,
) -> Result<Option<LabelLayout>, RenderError> {
    if edge.label.is_empty() {
        return Ok(None);
    }
    let styles = declarations(&label_style_text(edge));
    let spec = LabelSpec {
        fonts: fonts.clone(),
        text: &edge.label,
        label_type: edge.label_reading(),
        width,
        is_node: false,
        add_background: true,
        anchor: Anchor::Middle,
        wrap_in_style: false,
        styles: &styles,
        font_size,
        title: false,
    };
    label::layout_keeping_words(&spec).map(Some)
}

/// The size `insertEdgeLabel` records for a label: the label group's box, which holds the text and
/// its background.
#[must_use]
pub fn label_size(label: &LabelLayout) -> (f64, f64) {
    let group = match label.background {
        Some(background) => label.bbox.union(background),
        None => label.bbox,
    };
    // `edge.width` and `edge.height` are the `getBBox` of the label's group (edges.js 122), so
    // they are float32 values.
    let group = group.browser();
    (group.width, group.height)
}

/// Keep symbols clear of card outlines without moving bends, label anchors or bare ends.
fn inset_card_markers(points: &mut [Point], start: &str, end: &str) {
    let n = points.len();
    if n < 2 {
        return;
    }
    for (i, j, arrow) in [(0, 1, start), (n - 1, n - 2, end)] {
        let gap = if markers::ClassKind::from_arrow(arrow).is_some() {
            5.0
        } else if matches!(
            arrow,
            "only_one" | "zero_or_one" | "one_or_more" | "zero_or_more"
        ) {
            4.0
        } else {
            continue;
        };
        let dx = points[j].x - points[i].x;
        let dy = points[j].y - points[i].y;
        let length = ferrigura_jsmath::hypot(dx, dy);
        if length > gap + super::path::marker_offset(arrow).unwrap_or_default() {
            points[i].x += gap * dx / length;
            points[i].y += gap * dy / length;
        }
    }
}

/// The `d` of an edge, as `insertEdge` builds it for the points after layout: `rounded` through
/// `generate_rounded_path_from_ends`, otherwise the d3 curve with the marker accessors on the
/// corner-fixed points. `None` when the curve has no points.
fn path_data(edge: &Edge, curve_name: &str, radius: f64) -> Option<String> {
    let mut line_data: Vec<Point> = edge
        .points
        .iter()
        .copied()
        .filter(|p| !p.y.is_nan())
        .collect();
    let (start, end) = (&edge.arrow_type_start, &edge.arrow_type_end);
    inset_card_markers(&mut line_data, start, end);
    if edge.cubic_route {
        let [first, second, ..] = line_data.as_slice() else {
            return None;
        };
        let last = line_data.len() - 1;
        let start = if first == second { "" } else { start };
        let end = if line_data[last] == line_data[last - 1] {
            ""
        } else {
            end
        };
        return cubic_route_path(&apply_marker_offsets(&line_data, start, end));
    }
    if curve_name == "rounded" {
        let line_data = without_points_on_a_line(&line_data);
        let offset = apply_marker_offsets(&line_data, start, end);
        let pulled = super::path::pulled_back(&line_data, &offset);
        return Some(super::path::generate_rounded_path_joined(
            &offset, radius, pulled, edge.joins,
        ));
    }
    let fixed = fix_corners(&line_data);
    let accessor = line_with_offset(&fixed, start, end);
    curve_path(
        Curve::from_name(curve_name).unwrap_or(Curve::Basis),
        &accessor,
    )
}

/// The points of a route without those that lie on the straight line between their neighbors.
///
/// The layout keeps such points where a route passes a layer or leaves the box of a shape that is
/// no rectangle. A corner beside one is rounded with less than its radius, because a corner takes
/// at most half of each part that meets in it (`rounded_corner`).
fn without_points_on_a_line(points: &[Point]) -> Vec<Point> {
    let mut kept: Vec<Point> = Vec::with_capacity(points.len());
    for (index, &point) in points.iter().enumerate() {
        let on_a_line = match (kept.last(), points.get(index + 1)) {
            (Some(&before), Some(&after)) => {
                let cross = (point.x - before.x) * (after.y - point.y)
                    - (point.y - before.y) * (after.x - point.x);
                let along = (point.x - before.x) * (after.x - point.x)
                    + (point.y - before.y) * (after.y - point.y);
                cross.abs() < 1e-9 && along > 0.0
            }
            _ => false,
        };
        if !on_a_line {
            kept.push(point);
        }
    }
    kept
}

/// `strokeClasses` of `insertEdge`: the thickness and the pattern classes of the edge.
fn push_stroke_classes(out: &mut String, thickness: &str, pattern: &str) {
    let thickness = match thickness {
        "thick" => "edge-thickness-thick",
        "invisible" => "edge-thickness-invisible",
        _ => "edge-thickness-normal",
    };
    let pattern = match pattern {
        "dotted" => "edge-pattern-dotted",
        "dashed" => "edge-pattern-dashed",
        _ => "edge-pattern-solid",
    };
    out.push_str(thickness);
    out.push(' ');
    out.push_str(pattern);
}

/// `generateDashArray` of `edges.js`: the neo dash array of a dotted or dashed edge.
fn push_dash_array(out: &mut String, length: f64, start: f64, end: f64) {
    const MAX_DASH_PAIRS: f64 = 10_000.0;
    let middle = length - start - end;
    let raw = (middle / 4.0).floor();
    let pairs = if raw.is_finite() {
        raw.clamp(0.0, MAX_DASH_PAIRS) as usize
    } else {
        0
    };
    out.push_str("0 ");
    push_number_text(out, start);
    out.push(' ');
    for pair in 0..pairs {
        out.push_str(if pair == 0 { "2 2" } else { " 2 2" });
    }
    out.push(' ');
    push_number_text(out, end);
}

/// The first `stroke:` declaration of a style, as `pathStyle.match(/stroke:([^;]+)/)`.
fn stroke_color(style: &str) -> Option<&str> {
    let mut from = 0;
    while let Some(position) = style[from..].find("stroke:") {
        let start = from + position + "stroke:".len();
        let rest = &style[start..];
        let end = rest.find(';').unwrap_or(rest.len());
        if end > 0 {
            return Some(&rest[..end]);
        }
        from = start;
    }
    None
}

/// The line hops (`elk/lineHops.ts`): `None` when they are off; otherwise the style, `gap` for
/// `'gap'` and `arc` for anything else. The engine's key, `elk.lineHops`, wins when it is set, then
/// the top-level `lineHops`, then `arc`; a top-level `false` turns them off whatever the engine's
/// key says (Mermaid 13, D537).
pub fn jump_style(section: &Section<'_>) -> Option<JumpStyle> {
    if section.line_hops == Some(&Value::Bool(false)) {
        return None;
    }
    match section.elk.line_hops.as_ref().or(section.line_hops) {
        Some(Value::Bool(false)) => None,
        Some(value) if value.as_str() == Some("gap") => Some(JumpStyle::Gap),
        _ => Some(JumpStyle::Arc),
    }
}

/// What the paint of an edge holds before the line hops, and what the hops may change.
pub(crate) struct Painted {
    id: String,
    /// The path's `id`: `<diagramId>-<edge id>` (`edges.js` 837 and 860).
    path_id: String,
    /// The `data-points` of the path: its points before the marker offsets, as [`data_points`].
    points: String,
    pub(crate) d: Option<String>,
    /// The `d` before the parts that another edge of its line draws were left out
    /// (`super::shared_lines`), where `d` still draws something. The draw animation follows it.
    pub(super) whole: Option<String>,
    /// The tight box of `d`, taken when the line hops are cut.
    bbox: BBox,
    pub(crate) style: String,
    pub(crate) class: String,
    look: String,
    pub(crate) marker_start: Option<String>,
    pub(crate) marker_end: Option<String>,
    markers: String,
}

/// Paints the edges of a laid-out diagram: one path per edge, then the line hops over all of
/// them, as `paintLayoutData` and `applyElkLineJumps` do. `diagram_type` names the markers.
#[must_use]
pub fn paint_paths(
    edges: &[Edge],
    svg_id: &str,
    diagram_type: &str,
    section: &Section<'_>,
) -> Vec<EdgePath> {
    prepare_paths(
        edges,
        svg_id,
        diagram_type,
        section,
        jump_style(section),
        None,
    )
    .into_iter()
    .map(|painted| finish_path(painted, None))
    .collect()
}

/// The final paths, including line hops, before their SVG is serialized.
pub(crate) fn prepare_paths(
    edges: &[Edge],
    svg_id: &str,
    diagram_type: &str,
    section: &Section<'_>,
    jumps: Option<JumpStyle>,
    path_ids: Option<&[String]>,
) -> Vec<Painted> {
    let default_curve = section.flowchart.curve.clone();
    let radius = crate::style::EDGE_RADIUS;
    let mut created = std::collections::HashSet::new();
    let mut quadratics = QuadraticLengths::default();
    let (mut painted, mut geometries): (Vec<Painted>, Vec<PathGeometry>) = edges
        .iter()
        .enumerate()
        .map(|(index, edge)| {
            let (mut painted, geometry) = paint_edge(
                edge,
                svg_id,
                diagram_type,
                &default_curve,
                radius,
                &mut created,
                &mut quadratics,
            );
            if let Some(path_id) = path_ids.and_then(|ids| ids.get(index)) {
                painted.path_id.clone_from(path_id);
            }
            (painted, geometry)
        })
        .unzip();

    if let Some(style) = jumps {
        let indices: Vec<usize> = edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| !edge.cubic_route && edge.points.len() >= 2)
            .map(|(index, _)| index)
            .collect();
        if indices.len() >= 2 {
            let jumping: Vec<EdgeGeom> = indices
                .iter()
                .map(|&index| {
                    let edge = &edges[index];
                    // The hops are cut into the path that `path_data` drew.
                    let mut points = edge.points.clone();
                    inset_card_markers(&mut points, &edge.arrow_type_start, &edge.arrow_type_end);
                    if edge.curve.as_deref().unwrap_or(&default_curve) == "rounded" {
                        points = without_points_on_a_line(&points);
                    }
                    EdgeGeom {
                        id: edge.id.clone(),
                        points,
                        curve: edge.curve.clone(),
                        arrow_type_start: edge.arrow_type_start.clone(),
                        arrow_type_end: edge.arrow_type_end.clone(),
                        style: painted[index].style.clone(),
                        corner_radius: radius,
                        from_ends: true,
                        joins: edge.joins,
                        line: edge.line,
                    }
                })
                .collect();
            let config = LineJumpConfig {
                jump_radius: JUMP_RADIUS,
                jump_style: style,
            };
            for rewrite in line_jumps::apply_jumps_owned(jumping, &config, &mut quadratics) {
                let target = &mut painted[indices[rewrite.index]];
                geometries[indices[rewrite.index]] = rewrite.geometry;
                target.d = Some(rewrite.d);
                if let Some(style) = rewrite.style {
                    target.style = style;
                }
            }
        }
    }

    super::shared_lines::draw_once(edges, &mut painted, &mut geometries, &mut quadratics);
    for (path, geometry) in painted.iter_mut().zip(&geometries) {
        path.bbox = geometry.bounds().unwrap_or_default();
    }
    painted
}

impl Painted {
    /// The unbroken path that the draw animation follows.
    pub(crate) fn course(&self) -> Option<&str> {
        self.whole.as_deref().or(self.d.as_deref())
    }
}

/// Finishes a path, optionally with an animated serialization of the same geometry.
pub(crate) fn finish_path(painted: Painted, svg: Option<String>) -> EdgePath {
    let svg = svg.unwrap_or_else(|| format_path(&painted));
    EdgePath {
        id: painted.id,
        svg,
        bbox: painted.bbox,
        markers: painted.markers,
    }
}

/// The neo look draws margin markers except on animated edges (`edgeMarker.ts`).
pub(super) fn draws_margin_markers(edge: &Edge) -> bool {
    edge.look == "neo"
        && edge.animate != Some(true)
        && edge.animation.as_deref().is_none_or(str::is_empty)
        && !edge
            .css_compiled_styles
            .iter()
            .any(|style| style.contains("animation"))
}

/// `pathStyle` of `insertEdge`: the styles of the classes, then those of the edge, twice.
fn push_path_style(out: &mut String, edge: &Edge) {
    let start = out.len();
    for (index, style) in edge.css_compiled_styles.iter().enumerate() {
        if index > 0 {
            out.push(';');
        }
        out.push_str(style);
    }
    let has_class_styles = out.len() > start;
    if has_class_styles {
        out.push(';');
    }
    for style in &edge.style {
        out.push_str(style);
        out.push(';');
    }
    if has_class_styles {
        out.push(';');
    }
    out.push(';');
    for style in &edge.style {
        out.push(';');
        out.push_str(style);
    }
}

/// `insertEdge`'s path, before the line hops: the `d`, the style with the neo dash array, the
/// classes and the markers; the box is left empty. The geometry of the path comes with it.
fn paint_edge(
    edge: &Edge,
    svg_id: &str,
    diagram_type: &str,
    default_curve: &str,
    radius: f64,
    created: &mut std::collections::HashSet<String>,
    quadratics: &mut QuadraticLengths,
) -> (Painted, PathGeometry) {
    let curve_name = edge.curve.as_deref().unwrap_or(default_curve);
    let d = path_data(edge, curve_name, radius);
    let geometry = d.as_deref().map(PathGeometry::parse).unwrap_or_default();

    let margin = draws_margin_markers(edge);

    let mut class = String::with_capacity(64);
    class.push(' ');
    push_stroke_classes(&mut class, &edge.thickness, &edge.pattern);
    if !edge.classes.is_empty() {
        class.push(' ');
        class.push_str(&edge.classes);
    }
    if edge.animate == Some(true) {
        class.push_str(" edge-animation-fast");
    } else if let Some(animation) = edge
        .animation
        .as_deref()
        .filter(|animation| !animation.is_empty())
    {
        class.push_str(" edge-animation-");
        class.push_str(animation);
    }

    let mut style = String::with_capacity(80);
    if margin {
        let length = geometry.length_with(quadratics);
        let start_offset = marker_offset2(&edge.arrow_type_start).unwrap_or(0.0);
        let end_offset = marker_offset2(&edge.arrow_type_end).unwrap_or(0.0);
        style.push_str("stroke-dasharray: ");
        if matches!(edge.pattern.as_str(), "dotted" | "dashed") {
            push_dash_array(&mut style, length, start_offset, end_offset);
        } else {
            style.push_str("0 ");
            push_number_text(&mut style, start_offset);
            style.push(' ');
            push_number_text(&mut style, length - start_offset - end_offset);
            style.push(' ');
            push_number_text(&mut style, end_offset);
        }
        style.push_str("; stroke-dashoffset: 0;");
    }
    push_path_style(&mut style, edge);

    // No declaration of the dash array is a `stroke:`, so the first one is the edge's own.
    let colour = stroke_color(&style).filter(|colour| !colour.trim().is_empty());
    let mut markers_out = String::new();
    let mut marker = |arrow: &str, start: bool, markers_out: &mut String| -> Option<String> {
        // A class relation's marker is named by its kind, and a class relation has no color
        // (`edgeMarker.ts` names the marker after the diagram type, and the relation's style is
        // not a stroke color of the class syntax).
        if let Some(class) = markers::ClassKind::from_arrow(arrow) {
            return Some(format!(
                "url(#{})",
                markers::class_marker_id(svg_id, class, start, margin)
            ));
        }
        let kind = Kind::from_arrow(arrow)?;
        let id = markers::marker_id(svg_id, diagram_type, kind, start, margin);
        match colour {
            Some(colour) => {
                let colored = markers::coloured_id(&id, colour);
                if created.insert(colored.clone()) {
                    markers_out.push_str(&markers::coloured_marker(
                        svg_id,
                        diagram_type,
                        kind,
                        start,
                        margin,
                        colour,
                    ));
                }
                Some(format!("url(#{colored})"))
            }
            None => Some(format!("url(#{id})")),
        }
    };
    let marker_start = marker(&edge.arrow_type_start, true, &mut markers_out);
    let marker_end = marker(&edge.arrow_type_end, false, &mut markers_out);

    let painted = Painted {
        id: edge.id.clone(),
        path_id: format!("{svg_id}-{}", edge.id),
        points: data_points(&edge.points),
        d,
        whole: None,
        bbox: BBox::default(),
        style,
        class,
        look: edge.look.clone(),
        marker_start,
        marker_end,
        markers: markers_out,
    };
    (painted, geometry)
}

/// Appends the `<path>` element of a painted edge directly into `out`.
pub(crate) fn write_path_into(out: &mut String, painted: &Painted) {
    out.push_str("<path");
    if let Some(d) = &painted.d {
        out.push_str(" d=\"");
        escape_into(out, d);
        out.push('"');
    }
    out.push_str(" id=\"");
    escape_into(out, &painted.path_id);
    out.push_str("\" class=\"");
    escape_into(out, &painted.class);
    out.push_str("\" style=\"");
    escape_into(out, &painted.style);
    out.push_str("\" data-edge=\"true\" data-et=\"edge\" data-id=\"");
    escape_into(out, &painted.id);
    out.push_str("\" data-points=\"");
    out.push_str(&painted.points);
    out.push('"');
    if !painted.look.is_empty() {
        out.push_str(" data-look=\"");
        escape_into(out, &painted.look);
        out.push('"');
    }
    if let Some(marker) = &painted.marker_start {
        out.push_str(" marker-start=\"");
        escape_into(out, marker);
        out.push('"');
    }
    if let Some(marker) = &painted.marker_end {
        out.push_str(" marker-end=\"");
        escape_into(out, marker);
        out.push('"');
    }
    out.push_str("/>");
}

/// The `<path>` element of a painted edge.
pub(crate) fn format_path(painted: &Painted) -> String {
    let mut path = String::with_capacity(
        160 + painted.d.as_ref().map_or(0, String::len)
            + painted.points.len()
            + painted.style.len(),
    );
    write_path_into(&mut path, painted);
    path
}

/// Appends an un-animated painted edge directly into `edge_paths` and `colored_markers`, returning
/// its bounding box without allocating an intermediate `EdgePath` SVG string.
pub(crate) fn write_finished_path_into(
    painted: &Painted,
    edge_paths: &mut String,
    colored_markers: &mut String,
) -> BBox {
    write_path_into(edge_paths, painted);
    colored_markers.push_str(&painted.markers);
    painted.bbox
}

/// Paints an edge's label at its laid-out position, as `positionRenderedEdgeLabel` does: the
/// outer group at the edge's center (plus half the subgraph title margin), the inner group centered
/// on its text.
#[must_use]
pub fn paint_label(edge: &Edge, label: &LabelLayout, section: &Section<'_>) -> EdgeLabel {
    paint_label_at(edge, label, section, &edge.id, edge.x, edge.y)
}

/// Paints an edge's label using explicit `edge_id` and center `(x, y)` overrides without cloning
/// the [`Edge`].
#[must_use]
pub(crate) fn paint_label_at(
    edge: &Edge,
    label: &LabelLayout,
    section: &Section<'_>,
    edge_id: &str,
    x: Option<f64>,
    y: Option<f64>,
) -> EdgeLabel {
    let margin = section
        .flowchart
        .sub_graph_title_margin
        .as_ref()
        .map_or(0.0, |margin| {
            (margin.top.unwrap_or(0) + margin.bottom.unwrap_or(0)) as f64
        });
    let x = x.unwrap_or(0.0);
    let y = y.unwrap_or(0.0) + margin / 2.0;
    let text = label.bbox;
    let (text_x, text_y) = (text.x + text.width / 2.0, text.y + text.height / 2.0);
    // Draw the background as a chip: wider than the text, with round corners.
    let chip = label.background.map(|background| {
        let padding = crate::style::CHIP_PADDING;
        (
            BBox::new(
                background.x - padding,
                background.y,
                background.width + 2.0 * padding,
                background.height,
            ),
            crate::style::CHIP_RADIUS,
        )
    });
    let inner = match label.background {
        // `createText` restyles the background and the text of a label that has a background,
        // which an edge label with text has; without one it leaves both as they are.
        Some(_) => {
            let (background, text) = edge_label_styles(&label_style_text(edge));
            // Every diagram using this label must mask its edge. A shared inline default wins
            // over the half-opacity rules of individual types without replacing the theme fill
            // (including its explicit alpha) or a later authored declaration. Reference patch 12
            // applies the same paint-only correction to `createText`.
            label.svg_with_background_in(&text, &format!("opacity:1;{background}"), chip)
        }
        None => label.svg(&label_style_text(edge)),
    };
    let group = match label.background {
        Some(background) => text.union(chip.map_or(background, |(chip, _)| chip)),
        None => text,
    };
    let absolute = group.translate(x - text_x, y - text_y);
    let mut svg = String::with_capacity(inner.len() + edge_id.len() + 200);
    svg.push_str("<g class=\"edgeLabel\" transform=\"translate(");
    push_number_text(&mut svg, x);
    svg.push_str(", ");
    push_number_text(&mut svg, y);
    svg.push_str(")\"><g class=\"label\" data-id=\"");
    escape_into(&mut svg, edge_id);
    svg.push_str("\" transform=\"translate(");
    push_number_text(&mut svg, -text_x);
    svg.push_str(", ");
    push_number_text(&mut svg, -text_y);
    svg.push_str(")\">");
    svg.push_str(&inner);
    svg.push_str("</g></g>");
    EdgeLabel {
        svg,
        bbox: absolute,
    }
}

/// The edge paths of a diagram in the default rendering, with a gap under every edge label
/// (`docs/decisions/0023-the-default-rendering.md`): a mask over the whole drawing that hides the
/// edges in the rounded box of each label. `drawn` is the box the diagram covers; the mask reaches
/// beyond it, so that a stroke or an arrowhead at its border is not cut.
#[must_use]
pub(crate) fn with_label_gaps(
    edge_paths: &str,
    svg_id: &str,
    drawn: BBox,
    gaps: &[BBox],
) -> String {
    const BEYOND: f64 = 100.0;
    let push_box = |out: &mut String, bbox: BBox| {
        for (name, value) in [
            ("x=\"", bbox.x),
            ("\" y=\"", bbox.y),
            ("\" width=\"", bbox.width),
            ("\" height=\"", bbox.height),
        ] {
            out.push_str(name);
            push_number_text(out, value);
        }
        out.push('"');
    };
    let area = BBox::new(
        drawn.x - BEYOND,
        drawn.y - BEYOND,
        drawn.width + 2.0 * BEYOND,
        drawn.height + 2.0 * BEYOND,
    );
    let id = escape(svg_id);
    let radius = js_number(crate::style::CHIP_RADIUS);
    let mut out = String::with_capacity(edge_paths.len() + 2 * id.len() + 320 + gaps.len() * 144);
    out.push_str("<mask id=\"");
    out.push_str(&id);
    out.push_str("-label-gaps\" maskUnits=\"userSpaceOnUse\" ");
    push_box(&mut out, area);
    out.push_str("><rect ");
    push_box(&mut out, area);
    out.push_str(" fill=\"white\"/>");
    for &gap in gaps {
        out.push_str("<rect ");
        push_box(&mut out, gap);
        out.push_str(" rx=\"");
        out.push_str(&radius);
        out.push_str("\" ry=\"");
        out.push_str(&radius);
        out.push_str("\" fill=\"black\"/>");
    }
    out.push_str("</mask><g mask=\"url(#");
    out.push_str(&id);
    out.push_str("-label-gaps)\">");
    out.push_str(edge_paths);
    out.push_str("</g>");
    out
}

/// The center of an edge label in the default rendering, moved off the frame of a group
/// (`docs/decisions/0023-the-default-rendering.md`). The layout places a label on its edge without
/// regard to a frame that is pulled in afterwards, so a chip can sit on a frame's line. The label
/// then slides along the straight part of the edge it sits on, the shorter way, until its chip is
/// [`CHIP_MARGIN`](crate::style::CHIP_MARGIN) clear of the line. It stays where it is when it sits
/// on no axis-parallel part, or when that part is too short for the move.
#[must_use]
pub(crate) fn label_clear_of_frames(edge: &Edge, label: &LabelLayout, frames: &[BBox]) -> Point {
    let centre = Point::new(edge.x.unwrap_or(0.0), edge.y.unwrap_or(0.0));
    let (width, height) = label_size(label);
    let half = Point::new(width / 2.0 + crate::style::CHIP_PADDING, height / 2.0);
    let margin = crate::style::CHIP_MARGIN;
    const ON_LINE: f64 = 0.5;

    // The straight part of the edge the label sits on: a run of points on one axis-parallel line
    // that passes through the label's center.
    let mut part: Option<(bool, f64, f64)> = None;
    for horizontal in [true, false] {
        // Along the run and across it, for a point.
        let split = |point: Point| {
            if horizontal {
                (point.x, point.y)
            } else {
                (point.y, point.x)
            }
        };
        let (along, across) = split(centre);
        let mut run: Option<(f64, f64)> = None;
        for pair in edge.points.windows(2) {
            let ((a, a_across), (b, b_across)) = (split(pair[0]), split(pair[1]));
            let on_line =
                (a_across - across).abs() < ON_LINE && (b_across - across).abs() < ON_LINE;
            if on_line {
                let (low, high) = run.unwrap_or((a.min(b), a.max(b)));
                run = Some((low.min(a.min(b)), high.max(a.max(b))));
                continue;
            }
            if run.is_some_and(|(low, high)| low <= along && along <= high) {
                break;
            }
            run = None;
        }
        if let Some((low, high)) = run.filter(|(low, high)| *low <= along && along <= *high) {
            part = Some((horizontal, low, high));
            break;
        }
    }
    let Some((horizontal, from, to)) = part else {
        return centre;
    };
    // Along the part: the label's place and half its length. Across it: its place and half its width.
    let (mut along, half_along, across, half_across) = if horizontal {
        (centre.x, half.x, centre.y, half.y)
    } else {
        (centre.y, half.y, centre.x, half.x)
    };
    for frame in frames {
        let (lines, low, high) = if horizontal {
            (
                [frame.x, frame.x + frame.width],
                frame.y,
                frame.y + frame.height,
            )
        } else {
            (
                [frame.y, frame.y + frame.height],
                frame.x,
                frame.x + frame.width,
            )
        };
        // A frame whose side does not reach the label's row cannot cross the chip.
        if across + half_across < low || across - half_across > high {
            continue;
        }
        for line in lines {
            if line <= along - half_along - margin || line >= along + half_along + margin {
                continue;
            }
            let forward = line + margin + half_along;
            let backward = line - margin - half_along;
            let fits = |place: f64| place - half_along >= from && place + half_along <= to;
            let nearer_forward = (forward - along).abs() <= (backward - along).abs();
            let (first, second) = if nearer_forward {
                (forward, backward)
            } else {
                (backward, forward)
            };
            if fits(first) {
                along = first;
            } else if fits(second) {
                along = second;
            }
        }
    }
    if horizontal {
        Point::new(along, centre.y)
    } else {
        Point::new(centre.x, along)
    }
}

/// The marker definitions the flowchart uses, as `insertMarkers` writes them for `flowchart-v2`.
#[must_use]
pub fn markers(svg_id: &str) -> String {
    markers::markers(svg_id, markers::FLOWCHART)
}

#[cfg(test)]
mod tests {
    use ferrigura_model::config::MermaidConfig;

    use super::*;

    #[test]
    fn only_card_symbols_float_off_the_outline() {
        let line = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];
        let mut points = line;
        inset_card_markers(&mut points, "extension", "none");
        assert_eq!(points, [Point::new(5.0, 0.0), line[1]]);
        let mut points = line;
        inset_card_markers(&mut points, "only_one", "zero_or_more");
        assert_eq!(points, [Point::new(4.0, 0.0), Point::new(96.0, 0.0)]);
        let mut points = line;
        inset_card_markers(&mut points, "arrow_point", "md_parent");
        assert_eq!(points, line);
    }

    #[test]
    fn a_line_break_tag_becomes_a_newline() {
        assert_eq!(replace_line_breaks("a<br>b"), "a\nb");
        assert_eq!(replace_line_breaks("a<BR/>b<br />c</br>d"), "a\nb\nc\nd");
        assert_eq!(replace_line_breaks("a<b>c"), "a<b>c");
    }

    #[test]
    fn the_label_style_keeps_only_label_declarations() {
        let edge = Edge {
            css_compiled_styles: vec!["color:red".to_owned(), "fill:#fff".to_owned()],
            label_style: vec!["font-size:20px".to_owned(), "color:blue".to_owned()],
            ..Edge::default()
        };
        assert_eq!(
            label_style_text(&edge),
            "color:blue !important;font-size:20px !important"
        );
    }

    /// The pairs of `createText`'s replacements as Node 24 gives them for these styles.
    #[test]
    fn an_edge_label_restyles_its_background_and_text_as_create_text_does() {
        let cases = [
            (
                "color:Sienna !important",
                "color:Sienna !important",
                "fill:Sienna !important",
            ),
            ("stroke: #333; stroke-width: 1.5px;fill:none;", " ", " "),
            (
                "background:yellow !important;color:red !important;fill:blue !important",
                "fill:yellow !important;color:red !important;",
                "background:yellow !important;fill:red !important;",
            ),
            (
                "stroke:;fill:;color:x",
                "stroke:;fill:;color:x",
                "stroke:;fill:;fill:x",
            ),
            (
                "font-size:20px !important;stroke-width:4px !important;background-color:pink !important",
                "font-size:20px !important;background-color:pink !important",
                "font-size:20px !important;background-fill:pink !important",
            ),
        ];
        for (style, background, text) in cases {
            assert_eq!(
                edge_label_styles(style),
                (background.to_owned(), text.to_owned()),
                "{style}"
            );
        }
    }

    /// `btoa(JSON.stringify(points))` in Node 24 for the points of a reference edge, and with a
    /// coordinate that JSON writes as `null`.
    /// An edge from (0, 0) to (200, 0) with its label at `x` on it, and the label, 40 wide.
    fn labelled(x: f64) -> (Edge, LabelLayout) {
        let edge = Edge {
            points: vec![Point::new(0.0, 0.0), Point::new(200.0, 0.0)],
            x: Some(x),
            y: Some(0.0),
            ..Edge::default()
        };
        let label = LabelLayout::of_box(BBox::new(0.0, 0.0, 40.0, 20.0));
        (edge, label)
    }

    #[test]
    fn an_edge_label_slides_off_the_frame_it_sits_on() {
        // The chip is 40 wide and 5 wider on each side: it reaches 25 to each side of its center.
        let frame = [BBox::new(-100.0, -50.0, 200.0, 100.0)];
        // On the frame's right side at 100: the shorter way out is forward, 6 clear of the line.
        let (edge, label) = labelled(110.0);
        assert_eq!(
            label_clear_of_frames(&edge, &label, &frame),
            Point::new(131.0, 0.0)
        );
        // The shorter way is back into the frame.
        let (edge, label) = labelled(90.0);
        assert_eq!(
            label_clear_of_frames(&edge, &label, &frame),
            Point::new(69.0, 0.0)
        );
        // Clear of the line already, or beside a frame whose side does not reach its row.
        let (edge, label) = labelled(150.0);
        assert_eq!(
            label_clear_of_frames(&edge, &label, &frame),
            Point::new(150.0, 0.0)
        );
        let (edge, label) = labelled(110.0);
        let below = [BBox::new(-100.0, 40.0, 200.0, 100.0)];
        assert_eq!(
            label_clear_of_frames(&edge, &label, &below),
            Point::new(110.0, 0.0)
        );
    }

    #[test]
    fn an_edge_label_at_a_bend_slides_back_along_the_whole_straight_run() {
        let frame = [BBox::new(-100.0, -50.0, 200.0, 100.0)];
        let (mut edge, label) = labelled(120.0);
        // Two parts on one line up to the bend at 120, where the label sits; then the edge turns.
        edge.points = vec![
            Point::new(0.0, 0.0),
            Point::new(90.0, 0.0),
            Point::new(120.0, 0.0),
            Point::new(120.0, -80.0),
        ];
        // Forward there is no straight part left, so the chip moves back, 6 inside the frame's side.
        assert_eq!(
            label_clear_of_frames(&edge, &label, &frame),
            Point::new(69.0, 0.0)
        );
    }

    #[test]
    fn an_edge_label_stays_when_its_part_of_the_edge_is_too_short() {
        let frame = [BBox::new(-100.0, -50.0, 200.0, 100.0)];
        let (mut edge, label) = labelled(110.0);
        // The straight part ends at 140 and starts at 80: neither way has room for the chip.
        edge.points = vec![
            Point::new(80.0, 0.0),
            Point::new(140.0, 0.0),
            Point::new(140.0, 60.0),
        ];
        assert_eq!(
            label_clear_of_frames(&edge, &label, &frame),
            Point::new(110.0, 0.0)
        );
        // A label on a slanted part is left alone.
        edge.points = vec![Point::new(0.0, -50.0), Point::new(200.0, 50.0)];
        assert_eq!(
            label_clear_of_frames(&edge, &label, &frame),
            Point::new(110.0, 0.0)
        );
    }

    #[test]
    fn a_rounded_edge_turns_on_the_radius_it_is_given() {
        let edge = Edge {
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(0.0, 50.0),
                Point::new(50.0, 50.0),
            ],
            ..Edge::default()
        };
        // How far before the corner at (0, 50) the turn starts.
        let cut = |radius: f64| -> f64 {
            let d = path_data(&edge, "rounded", radius).expect("a path");
            let start = d
                .strip_prefix("M0,0L0,")
                .and_then(|rest| rest.split_once('Q'))
                .map(|(y, _)| y.parse::<f64>().expect("a number"))
                .expect("a turn");
            50.0 - start
        };
        // `generate_rounded_path_from_ends` cuts a right angle at the radius times the square root of two.
        assert!((cut(5.0) - 5.0 * std::f64::consts::SQRT_2).abs() < 1e-9);
        assert!((cut(crate::style::EDGE_RADIUS) - 10.0 * std::f64::consts::SQRT_2).abs() < 1e-9);
    }

    #[test]
    fn a_point_on_a_straight_part_does_not_shorten_the_turn() {
        // The layout left a point 24 before the corner at (0, 50), on the straight part.
        let edge = Edge {
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(0.0, 26.0),
                Point::new(0.0, 50.0),
                Point::new(50.0, 50.0),
            ],
            ..Edge::default()
        };
        let radius = crate::style::EDGE_RADIUS;
        let path = path_data(&edge, "rounded", radius).expect("a path");
        let start: f64 = path
            .strip_prefix("M0,0L0,")
            .and_then(|rest| rest.split_once('Q'))
            .map(|(y, _)| y.parse().expect("a number"))
            .expect("a turn");
        assert!((50.0 - start - 10.0 * std::f64::consts::SQRT_2).abs() < 1e-9);

        // A point at which the route turns back is no point of a straight part, and stays.
        let back = [
            Point::new(0.0, 0.0),
            Point::new(0.0, 50.0),
            Point::new(0.0, 20.0),
        ];
        assert_eq!(without_points_on_a_line(&back), back);
        // Several points in a row on one line go, and the ends stay.
        let line = [
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(20.0, 0.0),
            Point::new(30.0, 0.0),
        ];
        assert_eq!(
            without_points_on_a_line(&line),
            [Point::new(0.0, 0.0), Point::new(30.0, 0.0)]
        );
    }

    #[test]
    fn the_data_points_are_the_points_as_json_in_base64() {
        assert_eq!(
            data_points(&[Point::new(502.3125, 694.5), Point::new(648.5625, 694.5)]),
            "W3sieCI6NTAyLjMxMjUsInkiOjY5NC41fSx7IngiOjY0OC41NjI1LCJ5Ijo2OTQuNX1d"
        );
        assert_eq!(
            data_points(&[Point::new(f64::NAN, 1e-7)]),
            "W3sieCI6bnVsbCwieSI6MWUtN31d"
        );
    }

    #[test]
    fn the_label_declarations_skip_empty_entries() {
        assert_eq!(
            declarations("color:red !important;;"),
            vec!["color:red !important"]
        );
        assert!(declarations("").is_empty());
    }

    #[test]
    fn the_label_size_is_the_group_box() {
        let text = BBox::new(1.0, 1.0, 20.0, 17.0);
        let layout = LabelLayout {
            lines: Vec::new(),
            bbox: text,
            background: Some(BBox::new(-1.0, -1.0, 24.0, 21.0)),
            font_size: 14.0,
            title: false,
            anchor: Anchor::Middle,
        };
        assert_eq!(label_size(&layout), (24.0, 21.0));
        assert_eq!(label_size(&LabelLayout::of_box(text)), (20.0, 17.0));
    }

    #[test]
    fn a_stroke_color_is_the_first_match() {
        assert_eq!(
            stroke_color("fill:none;stroke:#f00;;;stroke:#0f0"),
            Some("#f00")
        );
        assert_eq!(stroke_color("stroke:;stroke:red"), Some("red"));
        assert_eq!(stroke_color("stroke-width:4px"), None);
    }

    #[test]
    fn the_dash_array_of_a_dotted_edge_has_pairs_between_its_ends() {
        let pairs = vec!["2 2"; 24].join(" ");
        assert_eq!(dash_array(100.0, 0.0, 4.0), format!("0 0 {pairs} 4"));
        assert_eq!(dash_array(3.0, 0.0, 4.0), "0 0  4");
    }

    #[test]
    fn the_stroke_classes_follow_the_thickness_and_pattern() {
        let classes = |thickness: &str, pattern: &str| {
            let mut out = String::new();
            push_stroke_classes(&mut out, thickness, pattern);
            out
        };
        assert_eq!(
            classes("normal", "normal"),
            "edge-thickness-normal edge-pattern-solid"
        );
        assert_eq!(
            classes("dotted", "dotted"),
            "edge-thickness-normal edge-pattern-dotted"
        );
        assert_eq!(
            classes("invisible", "invisible"),
            "edge-thickness-invisible edge-pattern-solid"
        );
    }

    #[test]
    fn the_jump_style_follows_the_configuration() {
        let mut config = MermaidConfig::default();
        assert_eq!(jump_style(&Section::of(&config)), Some(JumpStyle::Arc));
        config.elk.line_hops = Some(Value::from(serde_json::json!("gap")));
        assert_eq!(jump_style(&Section::of(&config)), Some(JumpStyle::Gap));
        config.elk.line_hops = Some(Value::from(serde_json::json!(false)));
        assert_eq!(jump_style(&Section::of(&config)), None);
    }

    #[test]
    fn the_engine_key_wins_over_the_top_level_line_hops_unless_that_is_false() {
        let mut config = MermaidConfig {
            line_hops: Some(Value::from(serde_json::json!("gap"))),
            ..MermaidConfig::default()
        };
        assert_eq!(jump_style(&Section::of(&config)), Some(JumpStyle::Gap));
        config.elk.line_hops = Some(Value::from(serde_json::json!("arc")));
        assert_eq!(jump_style(&Section::of(&config)), Some(JumpStyle::Arc));
        config.line_hops = Some(Value::from(serde_json::json!(true)));
        config.elk.line_hops = None;
        assert_eq!(jump_style(&Section::of(&config)), Some(JumpStyle::Arc));
        config.line_hops = Some(Value::from(serde_json::json!(false)));
        config.elk.line_hops = Some(Value::from(serde_json::json!("gap")));
        assert_eq!(jump_style(&Section::of(&config)), None);
    }

    #[test]
    fn the_markers_of_the_diagram_are_twelve() {
        let svg = markers("svg");
        assert_eq!(svg.matches("<marker ").count(), 12);
    }

    fn dash_array(length: f64, start: f64, end: f64) -> String {
        let mut out = String::new();
        push_dash_array(&mut out, length, start, end);
        out
    }

    #[test]
    fn dash_array_is_capped() {
        let huge = dash_array(1e10, 0.0, 4.0);
        assert!(huge.len() < 100_000);
    }

    #[test]
    fn empty_string_css_compiled_styles_matches_join_semantics() {
        let mut created = std::collections::HashSet::new();
        let make_edge = |css_compiled_styles: Vec<String>, style: Vec<String>| Edge {
            id: "e1".to_owned(),
            css_compiled_styles,
            style,
            points: vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)],
            ..Edge::default()
        };
        let (empty, _) = paint_edge(
            &make_edge(vec![], vec![]),
            "svg",
            markers::FLOWCHART,
            "basis",
            5.0,
            &mut created,
            &mut QuadraticLengths::default(),
        );
        let (single_empty, _) = paint_edge(
            &make_edge(vec![String::new()], vec![]),
            "svg",
            markers::FLOWCHART,
            "basis",
            5.0,
            &mut created,
            &mut QuadraticLengths::default(),
        );
        assert_eq!(single_empty.style, empty.style);

        let (with_style_empty, _) = paint_edge(
            &make_edge(vec![], vec!["stroke:red".to_owned()]),
            "svg",
            markers::FLOWCHART,
            "basis",
            5.0,
            &mut created,
            &mut QuadraticLengths::default(),
        );
        let (with_style_single_empty, _) = paint_edge(
            &make_edge(vec![String::new()], vec!["stroke:red".to_owned()]),
            "svg",
            markers::FLOWCHART,
            "basis",
            5.0,
            &mut created,
            &mut QuadraticLengths::default(),
        );
        assert_eq!(with_style_single_empty.style, with_style_empty.style);
    }
}
