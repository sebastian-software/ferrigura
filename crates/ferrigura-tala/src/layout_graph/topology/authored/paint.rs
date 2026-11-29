// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter.go and lib/color/gradient.go.

use crate::layout_graph::source_views::StepPaintAlpha;

mod css;

pub(super) fn alpha(value: Option<&str>) -> StepPaintAlpha {
    let Some(raw) = value else {
        return StepPaintAlpha::OpaqueDefault;
    };
    if let Some(stops) = gradient(raw) {
        return stops.map_or(StepPaintAlpha::InvalidGradient, StepPaintAlpha::Gradient);
    }
    css::alpha(raw).map_or(StepPaintAlpha::OpaqueDefault, StepPaintAlpha::Solid)
}

pub(crate) fn paint_alpha_bounds(value: Option<&str>) -> [u8; 2] {
    alpha(value).bounds()
}

fn gradient(raw: &str) -> Option<Option<Vec<u8>>> {
    let (radial, arguments) = if let Some(tail) = raw.strip_prefix("linear-gradient(") {
        (false, tail)
    } else {
        (true, raw.strip_prefix("radial-gradient(")?)
    };
    let arguments = arguments.strip_suffix(')')?;
    if arguments.is_empty() || arguments.contains('\n') {
        return None;
    }

    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth: usize = 0;
    for (slot, character) in arguments.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(arguments[start..slot].trim());
                start = slot + 1;
            }
            _ => {}
        }
    }
    if start < arguments.len() {
        parts.push(arguments[start..].trim());
    }
    let first = parts.first().copied().unwrap_or_default();
    let direction = if radial {
        matches!(first, "circle" | "ellipse")
    } else {
        first.ends_with("deg") || first.starts_with("to ")
    };
    let stops = &parts[usize::from(direction)..];
    Some(
        (!stops.is_empty())
            .then(|| {
                stops
                    .iter()
                    .map(|stop| stop_alpha(stop))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten(),
    )
}

fn stop_alpha(stop: &str) -> Option<u8> {
    if stop.is_empty() {
        return None;
    }
    let mut depth = 0;
    let mut color = stop;
    for (index, character) in stop.char_indices() {
        match character {
            '(' => depth += 1,
            ')' if depth == 0 => return None,
            ')' => depth -= 1,
            character if depth == 0 && character.is_whitespace() => {
                let position = stop[index..].trim();
                let number = position.strip_suffix('%').unwrap_or(position);
                if !css::float(number)?.is_finite() {
                    return None;
                }
                color = &stop[..index];
                break;
            }
            _ => {}
        }
    }
    (depth == 0).then(|| css::alpha(color).unwrap_or(255))
}
