// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/placement.go and internal/quality/labels.go.

use std::collections::HashMap;

use super::PADDING;
use crate::Point;
use crate::geometry::Box;
use crate::limits::sort_checked;

const SHARED_SEGMENT_CLEARANCE: f64 = 2.5 * PADDING;

#[derive(Clone, Copy)]
struct Span {
    start: f64,
    end: f64,
}

type Groups = HashMap<u64, (f64, Vec<Span>)>;

#[derive(Clone, Copy)]
pub(crate) enum SharedSegments {
    QualityScore,
    LabelPlacement,
}

pub(crate) fn shared_segment_boxes<'a, E>(
    paths: impl IntoIterator<Item = &'a [Point]>,
    mode: SharedSegments,
    mut step: impl FnMut() -> Result<(), E>,
) -> Result<Vec<Box>, E> {
    step()?;
    let mut vertical = Groups::new();
    let mut horizontal = Groups::new();
    for path in paths {
        step()?;
        for pair in path.windows(2) {
            step()?;
            if matches!(mode, SharedSegments::LabelPlacement) && pair[0] == pair[1] {
                continue;
            }
            if pair[0].x == pair[1].x {
                add_span(&mut vertical, pair[0].x, pair[0].y, pair[1].y);
            } else if pair[0].y == pair[1].y {
                add_span(&mut horizontal, pair[0].y, pair[0].x, pair[1].x);
            }
        }
    }

    let mut boxes = Vec::new();
    for (groups, horizontal) in [(vertical, false), (horizontal, true)] {
        for (axis, mut spans) in groups.into_values() {
            step()?;
            if spans.len() < 2 {
                continue;
            }
            sort_checked(
                &mut spans,
                |left, right| {
                    left.start < right.start || left.start == right.start && left.end < right.end
                },
                &mut step,
            )?;
            let mut previous = spans[0];
            let mut shared: Option<Span> = None;
            let mut add = |span: Span| {
                if horizontal {
                    boxes.push(Box {
                        x: span.start,
                        y: axis - SHARED_SEGMENT_CLEARANCE,
                        width: span.end - span.start,
                        height: 2.0 * SHARED_SEGMENT_CLEARANCE,
                    });
                } else {
                    boxes.push(Box {
                        x: axis - SHARED_SEGMENT_CLEARANCE,
                        y: span.start,
                        width: 2.0 * SHARED_SEGMENT_CLEARANCE,
                        height: span.end - span.start,
                    });
                }
            };
            for &span in &spans[1..] {
                step()?;
                if previous.end > span.start {
                    if matches!(mode, SharedSegments::LabelPlacement)
                        && let Some(overlap) = shared.filter(|overlap| span.start > overlap.end)
                    {
                        add(overlap);
                        shared = None;
                    }
                    let end = previous.end.min(span.end);
                    if let Some(overlap) = &mut shared {
                        overlap.end = overlap.end.max(end);
                    } else {
                        shared = Some(Span {
                            start: span.start,
                            end,
                        });
                    }
                } else if let Some(overlap) = shared.take() {
                    add(overlap);
                }
                if span.end > previous.end {
                    previous = span;
                }
            }
            if let Some(overlap) = shared {
                add(overlap);
            }
        }
    }

    // Go accounts for the expansion from segments into padded label boxes.
    for _ in &boxes {
        step()?;
    }
    Ok(boxes)
}

fn add_span(groups: &mut Groups, axis: f64, one: f64, two: f64) {
    let key = if axis == 0.0 { 0 } else { axis.to_bits() };
    groups
        .entry(key)
        .or_insert_with(|| (axis, Vec::new()))
        .1
        .push(Span {
            start: one.min(two),
            end: one.max(two),
        });
}
