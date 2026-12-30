//! The arrow markers: the flowchart's `point`, `circle` and `cross` of `rendering-elements/markers.js`,
//! with their end and start variants and the neo `-margin` variants, and the colored copies that
//! `edgeMarker.ts` makes for an edge with a stroke color; and the cardinality markers of ER
//! diagrams (`only_one`, `zero_or_one`, `one_or_more`, `zero_or_more`, and their `_neo` sets,
//! `markers.js` 580-867).
//!
//! The colors of the default markers are left to the stylesheet (`.marker` and `.marker.cross`,
//! decision 0011), so the definitions carry no fill or stroke. A colored copy carries its color
//! as a presentation attribute, as the reference writes it: the color is the edge's own, not a
//! theme token.

use crate::svg::{escape_into, push_number};

/// The diagram type that the reference puts in every marker id and class.
pub const FLOWCHART: &str = "flowchart-v2";

/// The diagram type of an ER diagram, in its marker ids and classes (`erDetector.ts`).
pub const ER: &str = "er";

/// The marker kinds an edge end can use: the flowchart's three in the order `markers.js` writes
/// them, and the four cardinalities of ER diagrams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `arrow_point`: a filled triangle.
    Point,
    /// `arrow_circle`: a circle.
    Circle,
    /// `arrow_cross`: a cross.
    Cross,
    /// `only_one`: two bars (ER).
    OnlyOne,
    /// `zero_or_one`: a bar and a circle (ER).
    ZeroOrOne,
    /// `one_or_more`: a crow's foot and a bar (ER).
    OneOrMore,
    /// `zero_or_more`: a crow's foot and a circle (ER).
    ZeroOrMore,
    /// `arrow_barb` and `arrow_barb_neo`: the barb of the state diagram (`markers.js` `barb`).
    Barb,
}

impl Kind {
    /// The kind of an arrow type; `None` for `none` and for the types that have no marker.
    #[must_use]
    pub fn from_arrow(arrow: &str) -> Option<Self> {
        match arrow {
            "arrow_point" => Some(Self::Point),
            "arrow_circle" => Some(Self::Circle),
            "arrow_cross" => Some(Self::Cross),
            // `edgeMarker.ts` 51-54: the ER arrow types and their marker names.
            "only_one" => Some(Self::OnlyOne),
            "zero_or_one" => Some(Self::ZeroOrOne),
            "one_or_more" => Some(Self::OneOrMore),
            "zero_or_more" => Some(Self::ZeroOrMore),
            "arrow_barb" | "arrow_barb_neo" => Some(Self::Barb),
            _ => None,
        }
    }

    /// The name of the marker type in the reference (`endMarkerType`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Circle => "circle",
            Self::Cross => "cross",
            Self::OnlyOne => "onlyOne",
            Self::ZeroOrOne => "zeroOrOne",
            Self::OneOrMore => "oneOrMore",
            Self::ZeroOrMore => "zeroOrMore",
            Self::Barb => "barb",
        }
    }

    /// Whether the reference's `arrowTypesMap` fills the marker with the stroke color.
    #[must_use]
    pub const fn fills(self) -> bool {
        matches!(self, Self::Point | Self::Barb)
    }

    /// Whether the reference's `arrowTypesWithMarginSupport` lists the kind: every flowchart kind
    /// does, and no ER kind does (`edgeMarker.ts` 59-69).
    #[must_use]
    pub const fn has_margin(self) -> bool {
        // The ER cardinalities have no margin variant; the state diagram's barb has one.
        matches!(self, Self::Point | Self::Circle | Self::Cross | Self::Barb)
    }
}

/// The child element of a marker: a path, a polygon, or a circle of radius 5 at (5, 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Child {
    Path(&'static str),
    Polygon(&'static str),
    Circle,
}

/// One marker definition of `markers.js`.
struct Definition {
    /// The part of the id after `<diagram>-`, such as `pointEnd-margin`.
    name: &'static str,
    kind: Kind,
    view_box: &'static str,
    ref_x: &'static str,
    ref_y: &'static str,
    width: &'static str,
    height: &'static str,
    child: Child,
    stroke_width: &'static str,
    dash: bool,
}

/// Every marker of the flowchart, in the order `insertMarkers` writes them: `point`, `circle`,
/// then `cross`, each with its end, start, end-margin and start-margin variants.
const DEFINITIONS: [Definition; 12] = [
    Definition {
        name: "pointEnd",
        kind: Kind::Point,
        view_box: "0 0 10 10",
        ref_x: "5",
        ref_y: "5",
        width: "8",
        height: "8",
        child: Child::Path("M 0 0 L 10 5 L 0 10 z"),
        stroke_width: "1",
        dash: true,
    },
    Definition {
        name: "pointStart",
        kind: Kind::Point,
        view_box: "0 0 10 10",
        ref_x: "4.5",
        ref_y: "5",
        width: "8",
        height: "8",
        child: Child::Path("M 0 5 L 10 10 L 10 0 z"),
        stroke_width: "1",
        dash: true,
    },
    Definition {
        name: "pointEnd-margin",
        kind: Kind::Point,
        view_box: "0 0 11.5 14",
        ref_x: "11.5",
        ref_y: "7",
        width: "10.5",
        height: "14",
        child: Child::Path("M 0 0 L 11.5 7 L 0 14 z"),
        stroke_width: "0",
        dash: true,
    },
    Definition {
        name: "pointStart-margin",
        kind: Kind::Point,
        view_box: "0 0 11.5 14",
        ref_x: "1",
        ref_y: "7",
        width: "11.5",
        height: "14",
        child: Child::Polygon("0,7 11.5,14 11.5,0"),
        stroke_width: "0",
        dash: true,
    },
    Definition {
        name: "circleEnd",
        kind: Kind::Circle,
        view_box: "0 0 10 10",
        ref_x: "11",
        ref_y: "5",
        width: "11",
        height: "11",
        child: Child::Circle,
        stroke_width: "1",
        dash: true,
    },
    Definition {
        name: "circleStart",
        kind: Kind::Circle,
        view_box: "0 0 10 10",
        ref_x: "-1",
        ref_y: "5",
        width: "11",
        height: "11",
        child: Child::Circle,
        stroke_width: "1",
        dash: true,
    },
    Definition {
        name: "circleEnd-margin",
        kind: Kind::Circle,
        view_box: "0 0 10 10",
        ref_x: "12.25",
        ref_y: "5",
        width: "14",
        height: "14",
        child: Child::Circle,
        stroke_width: "0",
        dash: true,
    },
    Definition {
        name: "circleStart-margin",
        kind: Kind::Circle,
        view_box: "0 0 10 10",
        ref_x: "-2",
        ref_y: "5",
        width: "14",
        height: "14",
        child: Child::Circle,
        stroke_width: "0",
        dash: true,
    },
    Definition {
        name: "crossEnd",
        kind: Kind::Cross,
        view_box: "0 0 11 11",
        ref_x: "12",
        ref_y: "5.2",
        width: "11",
        height: "11",
        child: Child::Path("M 1,1 l 9,9 M 10,1 l -9,9"),
        stroke_width: "2",
        dash: true,
    },
    Definition {
        name: "crossStart",
        kind: Kind::Cross,
        view_box: "0 0 11 11",
        ref_x: "-1",
        ref_y: "5.2",
        width: "11",
        height: "11",
        child: Child::Path("M 1,1 l 9,9 M 10,1 l -9,9"),
        stroke_width: "2",
        dash: true,
    },
    Definition {
        name: "crossEnd-margin",
        kind: Kind::Cross,
        view_box: "0 0 15 15",
        ref_x: "17.7",
        ref_y: "7.5",
        width: "12",
        height: "12",
        child: Child::Path("M 1,1 L 14,14 M 1,14 L 14,1"),
        stroke_width: "2.5",
        dash: false,
    },
    Definition {
        name: "crossStart-margin",
        kind: Kind::Cross,
        view_box: "0 0 15 15",
        ref_x: "-3.5",
        ref_y: "7.5",
        width: "12",
        height: "12",
        child: Child::Path("M 1,1 L 14,14 M 1,14 L 14,1"),
        stroke_width: "2.5",
        dash: true,
    },
];

/// The id of a marker, as `edgeMarker.ts` builds it: `<svgId>_<diagramType>-<name>`, with the end
/// or start name of the kind and `-margin` for the neo variants.
#[must_use]
pub fn marker_id(
    svg_id: &str,
    diagram_type: &str,
    kind: Kind,
    start: bool,
    margin: bool,
) -> String {
    let name = kind.name();
    let position = if start { "Start" } else { "End" };
    let suffix = if margin && kind.has_margin() {
        "-margin"
    } else {
        ""
    };
    let mut out = String::with_capacity(
        svg_id.len() + 1 + diagram_type.len() + 1 + name.len() + position.len() + suffix.len(),
    );
    out.push_str(svg_id);
    out.push('_');
    out.push_str(diagram_type);
    out.push('-');
    out.push_str(name);
    out.push_str(position);
    out.push_str(suffix);
    out
}

/// The id of the copy of a marker that carries a stroke color: the marker's id, then the color
/// with every character outside `[0-9A-Za-z]` replaced by `_` (one per UTF-16 unit, as the
/// reference's regular expression does).
#[must_use]
pub fn coloured_id(marker_id: &str, colour: &str) -> String {
    let mut out = String::with_capacity(marker_id.len() + 1 + colour.len());
    out.push_str(marker_id);
    out.push('_');
    for c in colour.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            for _ in 0..c.len_utf16() {
                out.push('_');
            }
        }
    }
    out
}

fn push_definition_xml(
    out: &mut String,
    svg_id: &str,
    diagram_type: &str,
    id_override: Option<&str>,
    definition: &Definition,
    color: Option<&str>,
) {
    out.push_str("<marker id=\"");
    if let Some(id) = id_override {
        escape_into(out, id);
    } else {
        escape_into(out, svg_id);
        out.push('_');
        escape_into(out, diagram_type);
        out.push('-');
        out.push_str(definition.name);
    }
    out.push_str("\" class=\"");
    match definition.kind {
        Kind::Cross => out.push_str("marker cross "),
        _ => out.push_str("marker "),
    }
    out.push_str(diagram_type);
    out.push_str("\" viewBox=\"");
    out.push_str(definition.view_box);
    out.push_str("\" refX=\"");
    out.push_str(definition.ref_x);
    out.push_str("\" refY=\"");
    out.push_str(definition.ref_y);
    out.push_str("\" markerUnits=\"userSpaceOnUse\" markerWidth=\"");
    out.push_str(definition.width);
    out.push_str("\" markerHeight=\"");
    out.push_str(definition.height);
    out.push_str("\" orient=\"auto\">");
    let push_style = |out: &mut String| {
        out.push_str("stroke-width: ");
        out.push_str(definition.stroke_width);
        if definition.dash {
            out.push_str("; stroke-dasharray: 1, 0;");
        } else {
            out.push(';');
        }
    };
    let push_paint = |out: &mut String, fills: bool| {
        if let Some(color) = color {
            out.push_str(" stroke=\"");
            escape_into(out, color);
            out.push('"');
            if fills {
                out.push_str(" fill=\"");
                escape_into(out, color);
                out.push('"');
            }
        }
    };
    match definition.child {
        Child::Path(d) => {
            out.push_str("<path d=\"");
            out.push_str(d);
            out.push_str("\" class=\"arrowMarkerPath\" style=\"");
            push_style(out);
            out.push('"');
            push_paint(out, definition.kind.fills());
            out.push_str("/>");
        }
        Child::Polygon(points) => {
            out.push_str("<polygon points=\"");
            out.push_str(points);
            out.push_str("\" class=\"arrowMarkerPath\" style=\"");
            push_style(out);
            out.push_str("\"/>");
        }
        Child::Circle => {
            out.push_str("<circle cx=\"5\" cy=\"5\" r=\"5\" class=\"arrowMarkerPath\" style=\"");
            push_style(out);
            out.push('"');
            push_paint(out, false);
            out.push_str("/>");
        }
    }
    out.push_str("</marker>");
}

/// The arrowheads of the default rendering (`docs/decisions/0023-the-default-rendering.md`), in the
/// place of the neo `point` markers of the same names: slimmer than the reference's, with a notch
/// at the back. The tip stays on the end of the path, so the path and its dash array are the
/// reference's.
const ARROW_POINTS: [Definition; 2] = [
    Definition {
        name: "pointEnd-margin",
        kind: Kind::Point,
        view_box: "0 0 10 9",
        ref_x: "10",
        ref_y: "4.5",
        width: "10",
        height: "9",
        child: Child::Path(ARROW_HEAD),
        stroke_width: "0",
        dash: true,
    },
    Definition {
        name: "pointStart-margin",
        kind: Kind::Point,
        view_box: "0 0 10 9",
        ref_x: "0",
        ref_y: "4.5",
        width: "10",
        height: "9",
        child: Child::Polygon("0,4.5 10,9 7.75,4.5 10,0"),
        stroke_width: "0",
        dash: true,
    },
];

/// The definition of a marker by its name: the rendering's arrowheads for the margin point
/// markers, else the base definitions.
fn definition_of(name: &str) -> Option<&'static Definition> {
    ARROW_POINTS
        .iter()
        .find(|definition| definition.name == name)
        .or_else(|| {
            DEFINITIONS
                .iter()
                .find(|definition| definition.name == name)
        })
}

/// The marker definitions of a flowchart, as `insertMarkers(element, ['point', 'circle', 'cross'])`
/// writes them: twelve markers, each with its id under the SVG's id.
#[must_use]
pub fn markers(svg_id: &str, diagram_type: &str) -> String {
    let mut out =
        String::with_capacity(DEFINITIONS.len() * (260 + svg_id.len() + diagram_type.len()));
    for definition in &DEFINITIONS {
        let definition = definition_of(definition.name).unwrap_or(definition);
        push_definition_xml(&mut out, svg_id, diagram_type, None, definition, None);
    }
    out
}

/// The four `point` markers of a diagram, as `insertMarkers(element, ['point'], type, id)` writes them
/// (`markers.js` 323-390): the first four definitions of [`markers`], under the diagram type's own name
/// (`<svgId>_<type>-pointEnd`, and so on). The mindmap appends them to its root group.
#[must_use]
pub fn point_markers(svg_id: &str, diagram_type: &str) -> String {
    let mut out = String::with_capacity(4 * (260 + svg_id.len() + diagram_type.len()));
    for definition in DEFINITIONS.iter().take(4) {
        push_definition_xml(&mut out, svg_id, diagram_type, None, definition, None);
    }
    out
}

/// The barb markers of the state diagram (`docs/decisions/0023-the-default-rendering.md`): the
/// arrowhead under the `-barbEnd` and `-barbEnd-margin` ids, so that the edges keep their paths.
/// The color comes from the style sheet.
#[must_use]
pub fn barb_markers(svg_id: &str, diagram_type: &str, neo: bool) -> String {
    let mut out = String::with_capacity(
        if neo { 460 } else { 230 } + (svg_id.len() + diagram_type.len()) * if neo { 2 } else { 1 },
    );
    let push_marker = |out: &mut String, suffix: &str, ref_x: &str| {
        out.push_str("<defs><marker id=\"");
        escape_into(out, svg_id);
        out.push('_');
        escape_into(out, diagram_type);
        out.push_str(suffix);
        out.push_str("\" viewBox=\"0 0 10 9\" refX=\"");
        out.push_str(ref_x);
        out.push_str("\" refY=\"4.5\" markerWidth=\"10\" markerHeight=\"9\" markerUnits=\"userSpaceOnUse\" orient=\"auto\"><path d=\"");
        out.push_str(ARROW_HEAD);
        out.push_str("\"></path></marker></defs>");
    };
    push_marker(&mut out, "-barbEnd", "10");
    if neo {
        push_marker(&mut out, "-barbEnd-margin", "8");
    }
    out
}

/// The outline of the arrowhead in its box of 10 by 9: the tip at the right, notched at the back.
const ARROW_HEAD: &str = "M 0 0 L 10 4.5 L 0 9 L 2.25 4.5 z";

/// The name of a marker in `markers.js` (`pointEnd-margin`, `crossStart`, ...), from its kind,
/// its end and whether it is the neo margin variant.
fn definition_name(kind: Kind, start: bool, margin: bool) -> String {
    let name = kind.name();
    let position = if start { "Start" } else { "End" };
    let suffix = if margin && kind.has_margin() {
        "-margin"
    } else {
        ""
    };
    let mut out = String::with_capacity(name.len() + position.len() + suffix.len());
    out.push_str(name);
    out.push_str(position);
    out.push_str(suffix);
    out
}

/// The copy of a marker with a stroke color, as `addEdgeMarker` makes it: the same definition
/// with the color on its paths and circles (and on the fill of a point), under the colored id.
#[must_use]
pub fn coloured_marker(
    svg_id: &str,
    diagram_type: &str,
    kind: Kind,
    start: bool,
    margin: bool,
    colour: &str,
) -> String {
    let name = definition_name(kind, start, margin);
    let original = marker_id(svg_id, diagram_type, kind, start, margin);
    let id = coloured_id(&original, colour);
    let definition = definition_of(&name).unwrap_or(&DEFINITIONS[0]);
    let mut out = String::with_capacity(280 + id.len() + diagram_type.len() + colour.len() * 2);
    push_definition_xml(
        &mut out,
        svg_id,
        diagram_type,
        Some(&id),
        definition,
        Some(colour),
    );
    out
}

/// The cardinality markers of an ER diagram (`docs/decisions/0023-the-default-rendering.md`).
/// Draw back from the inset path endpoint in user space. All three prongs of a crow's foot are
/// solid even on dashed lines. The ring uses the page background to hide the line behind it.
#[must_use]
pub fn er_markers(svg_id: &str) -> String {
    let mut out = String::with_capacity(8 * (300 + svg_id.len()));
    let push_bar = |out: &mut String, sign: f64, distance: f64| {
        let x = sign * distance;
        out.push_str("M ");
        push_number(out, x);
        out.push_str(",-");
        push_number(out, ER_BAR_HALF);
        out.push_str(" L ");
        push_number(out, x);
        out.push(',');
        push_number(out, ER_BAR_HALF);
    };
    let push_foot = |out: &mut String, sign: f64| {
        let apex = sign * ER_FOOT_LENGTH;
        let outline = sign * 0.0;
        out.push_str("M ");
        push_number(out, apex);
        out.push_str(",0 L ");
        push_number(out, outline);
        out.push_str(",-");
        push_number(out, ER_FOOT_HALF);
        out.push_str(" M ");
        push_number(out, apex);
        out.push_str(",0 L ");
        push_number(out, outline);
        out.push_str(",0 M ");
        push_number(out, apex);
        out.push_str(",0 L ");
        push_number(out, outline);
        out.push(',');
        push_number(out, ER_FOOT_HALF);
    };
    let push_ring = |out: &mut String, sign: f64, distance: f64| {
        out.push_str("<circle class=\"er-ring\" cx=\"");
        push_number(out, sign * (distance + ER_RING_RADIUS));
        out.push_str("\" cy=\"0\" r=\"");
        push_number(out, ER_RING_RADIUS);
        out.push_str("\"/>");
    };
    for kind in [
        Kind::OnlyOne,
        Kind::ZeroOrOne,
        Kind::OneOrMore,
        Kind::ZeroOrMore,
    ] {
        let name = kind.name();
        for start in [true, false] {
            // A start marker's x axis points away from its entity, an end marker's into it.
            let sign = if start { 1.0 } else { -1.0 };
            let position = if start { "Start" } else { "End" };
            out.push_str("<defs><marker id=\"");
            escape_into(&mut out, svg_id);
            out.push('_');
            out.push_str(ER);
            out.push('-');
            out.push_str(name);
            out.push_str(position);
            out.push_str("\" class=\"marker ");
            out.push_str(name);
            out.push(' ');
            out.push_str(ER);
            out.push_str("\" viewBox=\"-32 -10 64 20\" refX=\"0\" refY=\"0\" markerWidth=\"64\" markerHeight=\"20\" orient=\"auto\" markerUnits=\"userSpaceOnUse\">");
            match kind {
                Kind::OnlyOne => {
                    out.push_str("<path class=\"er-line\" d=\"");
                    push_bar(&mut out, sign, ER_NEAR);
                    out.push(' ');
                    push_bar(&mut out, sign, ER_NEAR + ER_BAR_GAP);
                    out.push_str("\"/>");
                }
                Kind::ZeroOrOne => {
                    out.push_str("<path class=\"er-line\" d=\"");
                    push_bar(&mut out, sign, ER_NEAR);
                    out.push_str("\"/>");
                    push_ring(&mut out, sign, ER_NEAR + ER_BAR_GAP);
                }
                Kind::OneOrMore => {
                    out.push_str("<path class=\"er-line\" d=\"");
                    push_foot(&mut out, sign);
                    out.push(' ');
                    push_bar(&mut out, sign, ER_FOOT_LENGTH + ER_BAR_GAP);
                    out.push_str("\"/>");
                }
                _ => {
                    out.push_str("<path class=\"er-line\" d=\"");
                    push_foot(&mut out, sign);
                    out.push_str("\"/>");
                    push_ring(&mut out, sign, ER_FOOT_LENGTH + ER_RING_GAP);
                }
            }
            out.push_str("</marker></defs>");
        }
    }
    out
}

/// How far the marker of an arrow type reaches from its tip along the edge, and 0 for an arrow type
/// without a marker.
#[must_use]
pub(crate) fn length(arrow: &str) -> f64 {
    let ring = 2.0 * ER_RING_RADIUS;
    match Kind::from_arrow(arrow) {
        Some(Kind::Point | Kind::Circle | Kind::Cross | Kind::Barb) => 10.0,
        Some(Kind::OnlyOne) => ER_NEAR + ER_BAR_GAP,
        Some(Kind::ZeroOrOne) => ER_NEAR + ER_BAR_GAP + ring,
        Some(Kind::OneOrMore) => ER_FOOT_LENGTH + ER_BAR_GAP,
        Some(Kind::ZeroOrMore) => ER_FOOT_LENGTH + ER_RING_GAP + ring,
        None => match ClassKind::from_arrow(arrow) {
            Some(ClassKind::Aggregation | ClassKind::Extension | ClassKind::Composition) => {
                CLASS_MARKER_OFFSET
            }
            Some(ClassKind::Dependency) => CLASS_ARROW_LENGTH,
            Some(ClassKind::Lollipop) => CLASS_LOLLIPOP_OFFSET,
            None => 0.0,
        },
    }
}

/// How far from the endpoint the nearest bar of an ER marker stands.
const ER_NEAR: f64 = 3.0;

/// The distance between two parts of an ER marker: two bars, a bar and a ring, or a crow's foot
/// and its bar.
const ER_BAR_GAP: f64 = 5.0;

/// Half the length of a bar of an ER marker.
const ER_BAR_HALF: f64 = 6.0;

/// How far from the endpoint the prongs of a crow's foot meet on the line.
const ER_FOOT_LENGTH: f64 = 13.0;

/// How far from the line the outer prongs of a crow's foot end.
const ER_FOOT_HALF: f64 = 7.0;

/// The radius of the ring of an ER marker.
const ER_RING_RADIUS: f64 = 4.25;

/// The distance between the point of a crow's foot and its ring.
const ER_RING_GAP: f64 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ids_follow_the_reference() {
        assert_eq!(
            marker_id("mermaid-svg", FLOWCHART, Kind::Point, false, false),
            "mermaid-svg_flowchart-v2-pointEnd"
        );
        assert_eq!(
            marker_id("mermaid-svg", FLOWCHART, Kind::Point, false, true),
            "mermaid-svg_flowchart-v2-pointEnd-margin"
        );
        assert_eq!(
            marker_id("mermaid-svg", FLOWCHART, Kind::Cross, true, true),
            "mermaid-svg_flowchart-v2-crossStart-margin"
        );
    }

    #[test]
    fn a_color_becomes_an_id_suffix() {
        assert_eq!(
            coloured_id("m_flowchart-v2-pointEnd", "#f00"),
            "m_flowchart-v2-pointEnd__f00"
        );
        assert_eq!(coloured_id("m", "red"), "m_red");
    }

    #[test]
    fn there_are_twelve_markers_with_their_margin_variants() {
        let svg = markers("svg", FLOWCHART);
        assert_eq!(svg.matches("<marker ").count(), 12);
        assert!(svg.contains("id=\"svg_flowchart-v2-pointEnd-margin\""));
        assert!(svg.contains("id=\"svg_flowchart-v2-crossStart-margin\""));
        assert!(svg.contains(
            "<marker id=\"svg_flowchart-v2-pointStart-margin\" class=\"marker flowchart-v2\" viewBox=\"0 0 10 9\" refX=\"0\" refY=\"4.5\" markerUnits=\"userSpaceOnUse\" markerWidth=\"10\" markerHeight=\"9\" orient=\"auto\"><polygon points=\"0,4.5 10,9 7.75,4.5 10,0\" class=\"arrowMarkerPath\" style=\"stroke-width: 0; stroke-dasharray: 1, 0;\"/></marker>"
        ));
    }

    #[test]
    fn the_er_kinds_map_from_their_arrow_types() {
        assert_eq!(Kind::from_arrow("only_one"), Some(Kind::OnlyOne));
        assert_eq!(Kind::from_arrow("zero_or_one"), Some(Kind::ZeroOrOne));
        assert_eq!(Kind::from_arrow("one_or_more"), Some(Kind::OneOrMore));
        assert_eq!(Kind::from_arrow("zero_or_more"), Some(Kind::ZeroOrMore));
        // `md_parent` has no marker in the reference (`edgeMarker.ts` 92-94).
        assert_eq!(Kind::from_arrow("md_parent"), None);
    }

    #[test]
    fn a_marker_reaches_as_far_as_its_last_part() {
        for (arrow, reach) in [
            ("arrow_point", 10.0),
            ("arrow_barb", 10.0),
            ("only_one", 8.0),
            ("zero_or_one", 16.5),
            ("one_or_more", 18.0),
            ("zero_or_more", 22.5),
            ("composition", 17.25),
            ("extension", 17.25),
            ("dependency", 9.0),
            ("lollipop", 13.5),
            ("md_parent", 0.0),
            ("none", 0.0),
        ] {
            assert!((length(arrow) - reach).abs() < 1e-9, "{arrow}");
        }
    }

    #[test]
    fn the_er_marker_ids_have_no_margin_variant() {
        // `arrowTypesWithMarginSupport` lists no ER type, so the neo look asks for the plain id.
        assert_eq!(
            marker_id("svg", ER, Kind::OnlyOne, false, true),
            "svg_er-onlyOneEnd"
        );
        assert_eq!(
            marker_id("svg", ER, Kind::ZeroOrMore, true, true),
            "svg_er-zeroOrMoreStart"
        );
    }

    #[test]
    fn the_er_markers_are_eight_in_defs_with_the_ids_the_edges_use() {
        let svg = er_markers("svg");
        assert_eq!(svg.matches("<defs><marker ").count(), 8, "{svg}");
        for kind in ["onlyOne", "zeroOrOne", "oneOrMore", "zeroOrMore"] {
            for position in ["Start", "End"] {
                let id = format!("id=\"svg_er-{kind}{position}\"");
                assert!(svg.contains(&id), "{id} in {svg}");
            }
        }
    }

    #[test]
    fn a_colored_point_carries_its_color_on_path_and_fill() {
        let marker = coloured_marker("svg", FLOWCHART, Kind::Point, false, false, "#f00");
        assert!(
            marker.starts_with("<marker id=\"svg_flowchart-v2-pointEnd__f00\""),
            "{marker}"
        );
        assert!(marker.contains("stroke=\"#f00\" fill=\"#f00\""), "{marker}");
    }

    #[test]
    fn a_colored_polygon_keeps_its_attributes() {
        let marker = coloured_marker("svg", FLOWCHART, Kind::Point, true, true, "red");
        assert!(!marker.contains("stroke=\"red\""), "{marker}");
    }

    #[test]
    fn marker_ids_escape_special_xml_characters_in_svg_id() {
        let id = "id\"&<>";
        let escaped = "id&quot;&amp;&lt;&gt;";
        for svg in [
            markers(id, FLOWCHART),
            point_markers(id, FLOWCHART),
            barb_markers(id, "stateDiagram", false),
            barb_markers(id, "stateDiagram", true),
            er_markers(id),
            class_markers(id),
            coloured_marker(id, FLOWCHART, Kind::Point, false, false, "#f00"),
        ] {
            assert!(svg.contains(&format!("id=\"{escaped}_")), "{svg}");
            assert!(!svg.contains("id=\"id\""), "{svg}");
        }
    }
}

/// The relation markers of a class diagram: the five kinds of `markers.js` (aggregation, extension,
/// composition, dependency, lollipop), each at both ends and in the neo variant with the margin.
/// The names are the arrow types of the layout data (`classDb.ts` `getArrowMarker`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    /// `aggregation`: a hollow diamond.
    Aggregation,
    /// `extension`: a hollow triangle.
    Extension,
    /// `composition`: a filled diamond.
    Composition,
    /// `dependency`: an open arrow head.
    Dependency,
    /// `lollipop`: a circle.
    Lollipop,
}

impl ClassKind {
    /// The kind of an arrow type of a class relation; `None` for `none` and the flowchart arrows.
    #[must_use]
    pub fn from_arrow(arrow: &str) -> Option<Self> {
        match arrow {
            "aggregation" => Some(Self::Aggregation),
            "extension" => Some(Self::Extension),
            "composition" => Some(Self::Composition),
            "dependency" => Some(Self::Dependency),
            "lollipop" => Some(Self::Lollipop),
            _ => None,
        }
    }

    /// The name of the kind in the marker's id and class.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Aggregation => "aggregation",
            Self::Extension => "extension",
            Self::Composition => "composition",
            Self::Dependency => "dependency",
            Self::Lollipop => "lollipop",
        }
    }
}

/// The diagram type the class markers are named with (`edgeMarker.ts` 99-100).
pub const CLASS: &str = "classDiagram";

/// The id of a class relation's marker: `<svgId>_classDiagram-<kind>Start|End`, with `-margin` for
/// the neo variant (`edgeMarker.ts` 59-69, 99-100).
#[must_use]
pub fn class_marker_id(svg_id: &str, kind: ClassKind, start: bool, margin: bool) -> String {
    let name = kind.name();
    let position = if start { "Start" } else { "End" };
    let suffix = if margin { "-margin" } else { "" };
    let mut out = String::with_capacity(
        svg_id.len() + 1 + CLASS.len() + 1 + name.len() + position.len() + suffix.len(),
    );
    out.push_str(svg_id);
    out.push('_');
    out.push_str(CLASS);
    out.push('-');
    out.push_str(name);
    out.push_str(position);
    out.push_str(suffix);
    out
}

fn push_class_marker_id_escaped(
    out: &mut String,
    svg_id: &str,
    kind: ClassKind,
    start: bool,
    margin: bool,
) {
    escape_into(out, svg_id);
    out.push('_');
    out.push_str(CLASS);
    out.push('-');
    out.push_str(kind.name());
    out.push_str(if start { "Start" } else { "End" });
    if margin {
        out.push_str("-margin");
    }
}

/// The relation markers of a class diagram (`docs/decisions/0023-the-default-rendering.md`).
/// Each is drawn in user space around the end of its path: the edge is pulled back by the
/// marker's offset plus 5 px of space between the tip and the outline. The hollow triangle of an
/// inheritance or a realization, the diamonds of an aggregation (hollow) and a composition
/// (filled), the open arrow of an association or a dependency (with the few points of line under
/// it that the offset takes off) and the ring of a lollipop. The style sheet gives them the
/// hairline of an outline and their colors.
#[must_use]
pub fn class_markers(svg_id: &str) -> String {
    let mut out = String::with_capacity(20 * (300 + svg_id.len()));
    for kind in [
        ClassKind::Aggregation,
        ClassKind::Extension,
        ClassKind::Composition,
        ClassKind::Dependency,
        ClassKind::Lollipop,
    ] {
        let name = kind.name();
        for (start, margin) in [(true, false), (false, false), (true, true), (false, true)] {
            // A start marker points away from its box: its shape is the end's, mirrored.
            let sign = if start { -1.0 } else { 1.0 };
            out.push_str("<defs><marker id=\"");
            push_class_marker_id_escaped(&mut out, svg_id, kind, start, margin);
            out.push_str("\" class=\"marker ");
            out.push_str(name);
            out.push(' ');
            out.push_str(CLASS);
            out.push_str("\" viewBox=\"-20 -10 40 20\" refX=\"0\" refY=\"0\" markerWidth=\"40\" markerHeight=\"20\" orient=\"auto\" markerUnits=\"userSpaceOnUse\">");
            match kind {
                ClassKind::Extension => {
                    out.push_str("<path class=\"marker-hollow\" d=\"M ");
                    push_number(&mut out, sign * 0.0);
                    out.push_str(",-");
                    push_number(&mut out, CLASS_TRIANGLE_HALF_WIDTH);
                    out.push_str(" L ");
                    push_number(&mut out, sign * CLASS_MARKER_OFFSET);
                    out.push_str(",0 L ");
                    push_number(&mut out, sign * 0.0);
                    out.push(',');
                    push_number(&mut out, CLASS_TRIANGLE_HALF_WIDTH);
                    out.push_str(" Z\"/>");
                }
                ClassKind::Aggregation | ClassKind::Composition => {
                    out.push_str(if kind == ClassKind::Composition {
                        "<path class=\"marker-filled\" d=\"M "
                    } else {
                        "<path class=\"marker-hollow\" d=\"M "
                    });
                    push_number(&mut out, sign * 0.0);
                    out.push_str(",0 L ");
                    push_number(&mut out, sign * (CLASS_MARKER_OFFSET / 2.0));
                    out.push_str(",-");
                    push_number(&mut out, CLASS_DIAMOND_HALF_WIDTH);
                    out.push_str(" L ");
                    push_number(&mut out, sign * CLASS_MARKER_OFFSET);
                    out.push_str(",0 L ");
                    push_number(&mut out, sign * (CLASS_MARKER_OFFSET / 2.0));
                    out.push(',');
                    push_number(&mut out, CLASS_DIAMOND_HALF_WIDTH);
                    out.push_str(" Z\"/>");
                }
                ClassKind::Dependency => {
                    out.push_str("<path class=\"marker-open\" d=\"M ");
                    push_number(
                        &mut out,
                        sign * (CLASS_DEPENDENCY_OFFSET - CLASS_ARROW_LENGTH),
                    );
                    out.push_str(",-4.5 L ");
                    push_number(&mut out, sign * CLASS_DEPENDENCY_OFFSET);
                    out.push_str(",0 L ");
                    push_number(
                        &mut out,
                        sign * (CLASS_DEPENDENCY_OFFSET - CLASS_ARROW_LENGTH),
                    );
                    out.push_str(",4.5 M 0,0 L ");
                    push_number(&mut out, sign * CLASS_DEPENDENCY_OFFSET);
                    out.push_str(",0\"/>");
                }
                ClassKind::Lollipop => {
                    out.push_str("<circle class=\"marker-hollow\" cx=\"");
                    push_number(&mut out, sign * (CLASS_LOLLIPOP_OFFSET / 2.0));
                    out.push_str("\" cy=\"0\" r=\"");
                    push_number(&mut out, CLASS_LOLLIPOP_OFFSET / 2.0);
                    out.push_str("\"/>");
                }
            }
            out.push_str("</marker></defs>");
        }
    }
    out
}

/// How far a class relation is pulled back for a triangle or a diamond (`markerOffsets`): the
/// length of the triangle and diamonds.
const CLASS_MARKER_OFFSET: f64 = 17.25;

/// Half the base of a class extension triangle.
const CLASS_TRIANGLE_HALF_WIDTH: f64 = 7.5;

/// Half the width of a class aggregation/composition diamond.
const CLASS_DIAMOND_HALF_WIDTH: f64 = 5.5;

/// How far a class relation is pulled back for its arrow (`markerOffsets`).
const CLASS_DEPENDENCY_OFFSET: f64 = 6.0;

/// The length of a class open arrow, from its back to its tip.
const CLASS_ARROW_LENGTH: f64 = 9.0;

/// How far a class relation is pulled back for a lollipop (`markerOffsets`): the ring's diameter.
const CLASS_LOLLIPOP_OFFSET: f64 = 13.5;
