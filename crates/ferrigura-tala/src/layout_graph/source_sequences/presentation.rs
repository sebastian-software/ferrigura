// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/step_paths.go and
// internal/layoutgraph/sequence.go.

use serde::{Deserialize, Serialize};

use super::geometry::{StepBody, sequence_advance, step_width};
use crate::Error;
use crate::labeling::CaptionPosition;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::limits::{WorkError, WorkGuard};
use crate::ovg_seed::{PortShape, step_wedge_width};
use crate::quality::Box;
use crate::quality::labels::overlaps;

/// One step's export order, layering and fill opacity.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepPaint {
    pub order: i64,
    #[serde(default)]
    pub z_index: i64,
    pub opaque: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Caption {
    position: CaptionPosition,
    text: String,
    width: f64,
    height: f64,
}

/// Measured input used to test whether a row of steps can be fused.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepPresentation {
    pub body: StepBody,
    pub desired_height: Option<f64>,
    label: Option<Caption>,
    icon_position: Option<CaptionPosition>,
    pub paint: Option<StepPaint>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    const fn is_horizontal(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

fn decoration_side(position: CaptionPosition) -> Option<Side> {
    match position {
        CaptionPosition::Top(_) => Some(Side::Top),
        CaptionPosition::Bottom(_) => Some(Side::Bottom),
        CaptionPosition::Left(_) => Some(Side::Left),
        CaptionPosition::Right(_) => Some(Side::Right),
        CaptionPosition::Inside(..) => None,
    }
}

#[derive(Clone, Copy)]
struct Decoration {
    owner: usize,
    side: Side,
    area: Box,
}

impl Decoration {
    fn new(
        owner: usize,
        position: CaptionPosition,
        body: Box,
        width: f64,
        height: f64,
    ) -> Option<Self> {
        let side = decoration_side(position)?;
        (width > 0.0 && height > 0.0).then(|| Self {
            owner,
            side,
            area: position.bounds(body, PortShape::Step, width, height),
        })
    }
}

impl StepPresentation {
    pub(crate) fn from_layout(
        node: &crate::layout_graph::LayoutNode,
        state: &crate::layout_graph::source_views::NodeState,
    ) -> Self {
        Self {
            body: StepBody {
                top_left: state.top_left,
                width: node.width,
                height: node.height,
                desired_width: node.desired_width,
            },
            desired_height: node.desired_height,
            label: node
                .label
                .as_ref()
                .zip(node.packing_decoration.label_position)
                .map(|(label, position)| Caption {
                    position,
                    text: label.text.clone(),
                    width: label.width,
                    height: label.height,
                }),
            icon_position: node.packing_decoration.icon_position,
            paint: state.step_paint,
        }
    }

    fn decorations(&self, owner: usize, body: Box) -> [Option<Decoration>; 2] {
        let label = self.label.as_ref().and_then(|label| {
            let mut decoration =
                Decoration::new(owner, label.position, body, label.width, label.height)?;
            if decoration.side.is_horizontal() {
                decoration.area.y += label.height / 4.0;
                decoration.area.height = label.height / 2.0;
                let text = &label.text;
                if !crate::layout_graph::source_views::plain_caption_spacing(text) {
                    if text.len() > 1024 || text.contains(['\r', '\n', '\t']) {
                        return None;
                    }
                    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let removed = u32::try_from(text.len() - collapsed.len()).ok()?;
                    let inset = f64::from(removed) * label.height;
                    if collapsed.is_empty() || decoration.area.width <= 2.0 * inset {
                        return None;
                    }
                    decoration.area.x += inset;
                    decoration.area.width -= 2.0 * inset;
                }
            }
            Some(decoration)
        });
        let icon = self.icon_position.and_then(|position| {
            let size = outside_icon_size(body);
            Decoration::new(owner, position, body, size, size)
        });
        [label, icon]
    }

    pub(crate) fn side_decoration_boxes(&self, owner: usize, body: Box) -> [Option<Box>; 2] {
        self.decorations(owner, body).map(|decoration| {
            decoration
                .filter(|item| item.side.is_horizontal())
                .map(|item| item.area)
        })
    }

    fn full_caption(&self, owner: usize, body: Box) -> Option<Decoration> {
        let label = self.label.as_ref()?;
        let side = decoration_side(label.position)?;
        if !side.is_horizontal() || label.text.trim().is_empty() {
            return None;
        }
        Decoration::new(owner, label.position, body, label.width, label.height)
    }
}

impl crate::layout_graph::source_views::GraphArena {
    /// Reserves both possible facing overhangs between fixed horizontal
    /// decorations on the explicitly connected steps.
    pub(crate) fn source_step_decoration_gap(&self, from: usize, to: usize) -> f64 {
        let decorations = |node: usize| {
            let raw = &self.ordered_graph.nodes[node];
            let step = StepPresentation::from_layout(raw, &self.node_state[node]);
            let body = Box {
                x: 0.0,
                y: 0.0,
                width: raw.width,
                height: raw.height,
            };
            step.decorations(node, body)
        };
        let a = &self.ordered_graph.nodes[from];
        let b = &self.ordered_graph.nodes[to];
        let from = decorations(from);
        let to = decorations(to);
        let mut gap = 0.0;
        for left in from
            .into_iter()
            .flatten()
            .filter(|decoration| !decoration.side.is_horizontal())
        {
            for right in to
                .into_iter()
                .flatten()
                .filter(|decoration| decoration.side == left.side)
            {
                let left_facing = left.area.right() - a.width - right.area.x;
                let right_facing = right.area.right() - b.width - left.area.x;
                gap = go_max(
                    gap,
                    (go_max(left_facing, right_facing) + crate::labeling::PADDING).ceil(),
                );
            }
        }
        gap
    }
}

fn outside_icon_size(body: Box) -> f64 {
    // The D2 exporter converts the shorter dimension to an integer first.
    let min = go_min(body.width, body.height).trunc();
    if min <= 0.0 {
        return 0.0;
    }
    go_min(go_min(min, go_max(32.0, (min / 2.0).ceil())), 64.0)
}

/// Checks the source height, matching wedge, caption and paint requirements.
///
/// # Errors
/// Returns cancellation or a work limit while considering the row.
pub fn compatible_step_geometry(
    steps: &[StepPresentation],
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let Some(first) = steps.first() else {
        return Err(Error::InvalidGraph);
    };
    let wedge = step_wedge_width(step_width(&first.body));
    let (mut height, mut min_authored_height) = (0.0, f64::INFINITY);
    for step in steps {
        tick(work)?;
        height = go_max(height, step.body.height);
        if step.desired_height.is_some() {
            min_authored_height = go_min(min_authored_height, step.body.height);
        }
        if height > min_authored_height || step_wedge_width(step_width(&step.body)) != wedge {
            return Ok(false);
        }
    }

    let mut painted = Vec::new();
    let mut x = 0.0;
    for (owner, step) in steps.iter().enumerate() {
        tick(work)?;
        let width = step_width(&step.body);
        let body = Box {
            x,
            y: 0.0,
            width,
            height,
        };
        for (index, item) in step.decorations(owner, body).into_iter().enumerate() {
            let full_cover_only = item.is_none();
            let decoration = match item {
                Some(item) => {
                    painted.push(item);
                    item
                }
                None if index == 0 => {
                    let Some(full) = step.full_caption(owner, body) else {
                        continue;
                    };
                    full
                }
                None => continue,
            };
            if decoration.side.is_horizontal()
                && face_covers(steps, x, height, decoration, full_cover_only, work)?
            {
                return Ok(false);
            }
        }
        x += sequence_advance(width);
    }
    if painted.len() > 1 {
        let levels = usize::BITS - (painted.len() - 1).leading_zeros();
        let units = i64::try_from(painted.len())
            .map_err(|_| Error::WorkLimit)?
            .saturating_mul(i64::from(levels));
        work.add(units).map_err(WorkError::into_layout_error)?;
        painted.sort_unstable_by(|a, b| {
            a.area
                .x
                .partial_cmp(&b.area.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for (slot, a) in painted.iter().enumerate() {
            for b in &painted[slot + 1..] {
                tick(work)?;
                if b.area.x >= a.area.right() {
                    break;
                }
                if a.owner != b.owner && overlaps(a.area, b.area, 0.0) {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

fn face_covers(
    steps: &[StepPresentation],
    mut x: f64,
    height: f64,
    item: Decoration,
    full_cover_only: bool,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let rightward = item.side == Side::Right;
    let mut slot = item.owner;
    loop {
        let next = if rightward {
            slot.checked_add(1)
        } else {
            slot.checked_sub(1)
        };
        let Some(next) = next else {
            break;
        };
        let Some(step) = steps.get(next) else {
            break;
        };
        tick(work)?;
        let width = step_width(&step.body);
        if rightward {
            x += sequence_advance(step_width(&steps[slot].body));
            if x >= item.area.right() {
                break;
            }
        } else {
            x -= sequence_advance(width);
            if x + width <= item.area.x {
                break;
            }
        }
        if let (Some(face), Some(owner)) = (step.paint, steps[item.owner].paint)
            && face.opaque
            && (face.z_index, face.order) > (owner.z_index, owner.order)
            && covers_decoration(x, width, height, item.area, full_cover_only)
        {
            return Ok(true);
        }
        slot = next;
    }
    Ok(false)
}

fn covers_decoration(x: f64, width: f64, height: f64, area: Box, full_cover_only: bool) -> bool {
    let top = go_max(0.0, area.y);
    let bottom = go_min(height, area.bottom());
    if top >= bottom {
        return false;
    }
    let wedge = step_wedge_width(width);
    let offset = |y: f64| wedge * (1.0 - (2.0 * y / height - 1.0).abs());
    let min_offset = go_min(offset(top), offset(bottom));
    let max_offset = offset(go_min(bottom, go_max(top, height / 2.0)));
    if full_cover_only {
        area.y >= 1.0
            && area.bottom() <= height - 1.0
            && area.x >= x + max_offset + 1.0
            && area.right() <= x + width - wedge + min_offset - 1.0
    } else {
        let left = x + min_offset;
        let right = x + width - wedge + max_offset;
        go_min(right, area.right()) - go_max(left, area.x) >= 1.0
    }
}

fn tick(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}
