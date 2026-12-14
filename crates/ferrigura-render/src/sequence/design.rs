//! The default rendering of the sequence diagram (`docs/decisions/0023-the-default-rendering.md`,
//! `docs/diagrams/sequence.md#default-look`): the measures it gives the renderer's own layout pass,
//! and the parts it colors by their role. The colors are the default's theme variables
//! (`crate::design::theme_variables`), the rules are in the style sheet (`style.rs`).

use super::conf::Conf;
use super::layout::is_arrow;
use super::model::Layout;

/// The default weight of a participant's name.
pub const NAME_WEIGHT: f64 = 700.0;

/// The room between a participant's name and the sides of its box.
pub const PARTICIPANT_SIDE_ROOM: f64 = 24.0;

/// The room between a participant's name and the top and the bottom of its box.
pub const PARTICIPANT_ROW_ROOM: f64 = 12.0;

/// The least width of a rectangular participant's header.
pub const PARTICIPANT_MIN_WIDTH: f64 = 156.0;

/// The least height of a rectangular participant's header.
pub const PARTICIPANT_MIN_HEIGHT: f64 = 56.0;

/// The distance an open-ended lifeline extends after the sequence.
pub const LIFELINE_TAIL: f64 = 27.0;

/// The minimum vertical pitch of successive message arrows.
pub const MESSAGE_PITCH: f64 = 72.0;

/// The distance from the arrow to the center of the last line of its label.
pub const MESSAGE_LABEL_GAP: f64 = 22.0;

/// The most messages in a sequence that omits its repeated participant row by default.
const SHORT_SEQUENCE_MESSAGES: usize = 4;

/// The room a queue's column adds for the end of its cylinder, which stands at its right.
pub const QUEUE_CAP: f64 = 24.0;

/// The space added to a message label's padded width when sizing its span between lifelines.
/// This is also the least gap between two participant boxes.
pub const ACTOR_MARGIN: f64 = 40.0;

/// The least distance between two neighboring lifelines. The columns share one pitch, this or the
/// widest participant's box and [`ACTOR_MARGIN`], unless a label between them needs more.
pub const MIN_PITCH: f64 = 314.0;

/// The room at the left and the right of a frame's keyword in its tag.
pub const TAG_SIDE_ROOM: f64 = 10.0;

/// The height of a frame's tag.
pub const TAG_HEIGHT: f64 = 26.0;

/// The room between a frame's tag and its title, and the inset of a section's title.
pub const TITLE_GAP: f64 = 10.0;

/// The room a label's gap in the lifelines leaves around its text.
pub const GAP_PADDING: f64 = 4.0;

/// The corner radius of a participant's box.
pub const PARTICIPANT_RADIUS: f64 = 14.0;

/// The corner radius of a frame of `loop`, `alt`, `opt`, `par`, `critical` and `break`.
pub const FRAME_RADIUS: f64 = 8.0;

/// The corner radius of a box around participants and of a `rect` background.
pub const BOX_RADIUS: f64 = 12.0;

/// The corner radius of an activation bar.
pub const ACTIVATION_RADIUS: f64 = 2.0;

/// The role of a participant by its type, which the style sheet colors: a person (`actor`), and a
/// store of data (`database`, as the flowchart's cylinder). Other types stay neutral.
#[must_use]
pub fn participant_role(actor_type: &str) -> Option<&'static str> {
    match actor_type {
        "actor" => Some("actor"),
        "database" => Some("data"),
        _ => None,
    }
}

/// The role of a frame by its keyword: `alt` and `opt` choose, as the flowchart's decision does.
/// The other frames stay neutral.
#[must_use]
pub fn frame_role(keyword: &str) -> Option<&'static str> {
    match keyword {
        "alt" | "opt" => Some("decision"),
        _ => None,
    }
}

/// The weight of the configuration's defaults, which the default replaces for the names.
const DEFAULT_WEIGHT: f64 = 400.0;

/// The `actorMargin` of the configuration's defaults, which the default replaces.
const DEFAULT_ACTOR_MARGIN: f64 = 50.0;

/// Apply the default's font sizes, spacing, and neo geometry. The participant row is as high
/// as its tallest participant needs.
pub fn measures(conf: &mut Conf, has_explicit_font_size: bool) {
    if !has_explicit_font_size && conf.actor_font.size == 16.0 {
        conf.actor_font.size = 20.0;
        conf.message_font.size = 18.0;
    }
    if conf.actor_font.weight == DEFAULT_WEIGHT {
        conf.actor_font.weight = NAME_WEIGHT;
    }
    if conf.actor_margin == DEFAULT_ACTOR_MARGIN {
        conf.actor_margin = ACTOR_MARGIN;
    }
    if conf.diagram_margin_x == 50.0 {
        conf.diagram_margin_x = 30.0;
    }
    if conf.diagram_margin_y == 10.0 {
        conf.diagram_margin_y = 12.0;
    }
    conf.neo = true;
    conf.height = 0.0;
}

/// The height of a participant's box for the height of its name.
#[must_use]
pub fn participant_height(text_height: f64) -> f64 {
    (text_height + 2.0 * PARTICIPANT_ROW_ROOM).max(PARTICIPANT_MIN_HEIGHT)
}

/// The width of a participant's column for the width of its name: the box's, at least
/// [`PARTICIPANT_MIN_WIDTH`].
#[must_use]
pub fn participant_width(text_width: f64) -> f64 {
    (text_width + 2.0 * PARTICIPANT_SIDE_ROOM).max(PARTICIPANT_MIN_WIDTH)
}

/// Preserve an explicit footer setting. Short sequences can fit both the headers and all messages
/// in one view, so they omit a repeat of the headers by default.
pub fn mirror_actors(layout: &Layout, explicit: Option<bool>) -> bool {
    explicit.unwrap_or_else(|| {
        layout
            .messages
            .iter()
            .filter(|message| is_arrow(message.line_type))
            .nth(SHORT_SEQUENCE_MESSAGES)
            .is_some()
    })
}

/// The sole participant involved in the most messages. Each arrow counts once per endpoint,
/// including a self message, and declarations and notes do not count.
pub fn primary_participant(layout: &Layout) -> Option<usize> {
    let mut counts = vec![0_usize; layout.actors.len()];
    for message in layout
        .messages
        .iter()
        .filter(|message| is_arrow(message.line_type))
    {
        let from = message
            .from
            .as_deref()
            .and_then(|id| layout.actor_index(id));
        let to = message.to.as_deref().and_then(|id| layout.actor_index(id));
        if let Some(from) = from {
            counts[from] += 1;
        }
        if let Some(to) = to.filter(|to| Some(*to) != from) {
            counts[to] += 1;
        }
    }
    let most = counts.iter().copied().max().filter(|count| *count > 0)?;
    let mut busiest = counts
        .iter()
        .enumerate()
        .filter(|(_, count)| **count == most);
    let (index, _) = busiest.next()?;
    (busiest.next().is_none() && layout.actors[index].actor_type == "participant").then_some(index)
}

/// A box in which a label interrupts the lifelines: its left, top, width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl Gap {
    /// The gap of a text whose box is `width` by `height` at (`x`, `y`), with [`GAP_PADDING`]
    /// around it.
    #[must_use]
    pub fn around(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x: x - GAP_PADDING,
            y: y - GAP_PADDING,
            width: width + 2.0 * GAP_PADDING,
            height: height + 2.0 * GAP_PADDING,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_participant_box_fits_its_name_with_a_least_width() {
        assert_eq!(participant_width(20.0), PARTICIPANT_MIN_WIDTH);
        assert_eq!(participant_width(150.0), 198.0);
        assert_eq!(participant_height(19.0), PARTICIPANT_MIN_HEIGHT);
        assert_eq!(participant_height(70.0), 94.0);
    }

    #[test]
    fn the_frame_roles_are_the_choices() {
        assert_eq!(frame_role("alt"), Some("decision"));
        assert_eq!(frame_role("opt"), Some("decision"));
        assert_eq!(frame_role("loop"), None);
        assert_eq!(participant_role("database"), Some("data"));
        assert_eq!(participant_role("queue"), None);
    }
}
