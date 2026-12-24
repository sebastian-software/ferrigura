//! The definitions the sequence diagram appends to its SVG before the drawing: the arrowheads,
//! the sequence number marker, and the drop shadow (`svgDraw.js:1631-1810`, `:2076-2140`). Each is
//! a `defs` element, which holds no geometry of its own but is referred to by id from the drawing.

use std::fmt::Write as _;

use ferrigura_model::sequence::LineType;

use super::messages::{is_dotted, marker_end, marker_start};
use crate::style::Tone;
use crate::svg::escape_into;

/// The arrowhead markers: the name of each, the attributes after its id, and the path it draws.
/// They are the arrowhead, the cross, the filled head and the four half arrows
/// (`insertArrowHead`, `insertArrowCrossHead`, `insertArrowFilledHead`,
/// `insertSolidTopArrowHead`, `insertSolidBottomArrowHead`, `insertStickTopArrowHead`,
/// `insertStickBottomArrowHead`). The arrowhead has the default rendering's outline in a box of
/// 8 by 8. The cross and the stick arrows are strokes without a fill.
const ARROW_MARKERS: [(&str, &str, &str); 7] = [
    (
        "arrowhead",
        r#"refX="7.2" refY="4" markerUnits="userSpaceOnUse" markerWidth="8" markerHeight="8" orient="auto-start-reverse""#,
        r#"<path d="M 0 0 L 8 4 L 0 8 L 1.6 4 z" class="messageArrowFill"/>"#,
    ),
    (
        "crosshead",
        r#"markerWidth="15" markerHeight="8" orient="auto" refX="4" refY="4.5""#,
        r##"<path fill="none" stroke="#000000" stroke-width="1pt" style="stroke-dasharray: 0, 0;" d="M 1,2 L 6,7 M 6,2 L 1,7" class="messageArrowStroke"/>"##,
    ),
    (
        "filled-head",
        r#"refX="15.5" refY="7" markerWidth="20" markerHeight="28" orient="auto""#,
        r#"<path d="M 18,7 L9,13 L14,7 L9,1 Z" class="messageArrowFill"/>"#,
    ),
    (
        "solidTopArrowHead",
        r#"refX="7.9" refY="7.25" markerUnits="userSpaceOnUse" markerWidth="12" markerHeight="12" orient="auto-start-reverse""#,
        r#"<path d="M 0 0 L 10 8 L 0 8 z" class="messageArrowFill"/>"#,
    ),
    (
        "solidBottomArrowHead",
        r#"refX="7.9" refY="0.75" markerUnits="userSpaceOnUse" markerWidth="12" markerHeight="12" orient="auto-start-reverse""#,
        r#"<path d="M 0 0 L 10 0 L 0 8 z" class="messageArrowFill"/>"#,
    ),
    (
        "stickTopArrowHead",
        r#"refX="7.5" refY="7" markerUnits="userSpaceOnUse" markerWidth="12" markerHeight="12" orient="auto-start-reverse""#,
        r#"<path d="M 0 0 L 7 7" stroke="black" stroke-width="1.5" fill="none" class="messageArrowStroke"/>"#,
    ),
    (
        "stickBottomArrowHead",
        r#"refX="7.5" refY="0" markerUnits="userSpaceOnUse" markerWidth="12" markerHeight="12" orient="auto-start-reverse""#,
        r#"<path d="M 0 7 L 7 0" stroke="black" stroke-width="1.5" fill="none" class="messageArrowStroke"/>"#,
    ),
];

/// The markup of the definitions, in the order the reference appends them: the arrowhead, the
/// cross, the filled head, the sequence number (`insertSequenceNumber`), the half arrows, then the
/// default rendering's reply versions of the markers that dotted messages use, and its drop
/// shadow.
#[must_use]
pub fn definitions(id: &str, tone: Tone, line_types: impl Iterator<Item = LineType>) -> String {
    let mut prefix = String::new();
    escape_into(&mut prefix, id);
    let mut out = String::with_capacity(4096);
    for (index, marker) in ARROW_MARKERS.iter().enumerate() {
        if index == 3 {
            let _ = write!(
                out,
                r#"<defs><marker id="{prefix}-sequencenumber" refX="15" refY="15" markerWidth="60" markerHeight="40" orient="auto"><circle cx="15" cy="15" r="6"/></marker></defs>"#
            );
        }
        push_arrow_marker(&mut out, &prefix, marker, false);
    }
    let mut reply_heads: Vec<&str> = Vec::new();
    for line_type in line_types.filter(|&line_type| is_dotted(line_type)) {
        for head in [marker_start(line_type), marker_end(line_type)]
            .into_iter()
            .flatten()
        {
            if !reply_heads.contains(&head) {
                reply_heads.push(head);
            }
        }
    }
    for marker in &ARROW_MARKERS {
        if reply_heads.contains(&marker.0) {
            push_arrow_marker(&mut out, &prefix, marker, true);
        }
    }
    push_drop_shadow(&mut out, &prefix, tone);
    out
}

/// Appends the `defs` of an arrowhead marker for calls or replies. `prefix` is the escaped id of
/// the diagram.
fn push_arrow_marker(
    out: &mut String,
    prefix: &str,
    (name, attributes, path): &(&str, &str, &str),
    reply: bool,
) {
    let id = message_marker_id(prefix, name, reply);
    let class = if reply {
        "messageArrow messageReply"
    } else {
        "messageArrow"
    };
    let _ = write!(
        out,
        r#"<defs><marker id="{id}" {attributes} class="{class}">{path}</marker></defs>"#
    );
}

/// The SVG id of the marker referenced by a call or reply.
pub(super) fn message_marker_id(id: &str, name: &str, reply: bool) -> String {
    let suffix = if reply { "-reply" } else { "" };
    format!("{id}-{name}{suffix}")
}

/// Appends the drop shadow of the default rendering: short and soft, under the neo look's id. The
/// style sheet sets the flood per scheme.
fn push_drop_shadow(out: &mut String, prefix: &str, tone: Tone) {
    let (flood, opacity) = crate::style::flood_attributes(tone);
    let _ = write!(
        out,
        r#"<defs><filter id="{prefix}-drop-shadow" height="130%" width="130%"><feDropShadow dx="0" dy="1" stdDeviation="1.5" flood-opacity="{opacity}" flood-color="{flood}"/></filter></defs>"#
    );
}
