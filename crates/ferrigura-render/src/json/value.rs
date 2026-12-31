//! Which values of a style CSS reads.
//!
//! A browser leaves a declaration out that it cannot read. The colors of a box and of a row are
//! custom properties, though, which take any text: there a color that is none would not leave the
//! color before it, but take every color away.

use ferrigura_model::theme::khroma;

/// Whether a text is a value that a property takes.
pub(super) type Check = fn(&str) -> bool;

/// The longest value, in bytes. A value is written once for each box and row that it applies to.
pub(super) const LONGEST: usize = 200;

/// The colors by name that depend on the page.
const PAGE_COLORS: [&str; 20] = [
    "currentcolor",
    "accentcolor",
    "accentcolortext",
    "activetext",
    "buttonborder",
    "buttonface",
    "buttontext",
    "canvas",
    "canvastext",
    "field",
    "fieldtext",
    "graytext",
    "highlight",
    "highlighttext",
    "linktext",
    "mark",
    "marktext",
    "selecteditem",
    "selecteditemtext",
    "visitedtext",
];

/// The color spaces that `color()` takes.
const SPACES: [&str; 9] = [
    "srgb",
    "srgb-linear",
    "display-p3",
    "a98-rgb",
    "prophoto-rgb",
    "rec2020",
    "xyz",
    "xyz-d50",
    "xyz-d65",
];

/// The units of a length.
const UNITS: [&str; 13] = [
    "px", "rem", "em", "ex", "ch", "pt", "pc", "cm", "mm", "in", "vw", "vh", "%",
];

/// The units of a color's channel.
const CHANNEL_UNITS: [&str; 5] = ["%", "deg", "grad", "rad", "turn"];

/// The words of a `text-decoration`, besides its color and its thickness.
const DECORATIONS: [&str; 11] = [
    "none",
    "underline",
    "overline",
    "line-through",
    "solid",
    "double",
    "dotted",
    "dashed",
    "wavy",
    "auto",
    "from-font",
];

/// Whether a text is a color.
pub(super) fn is_color(text: &str) -> bool {
    khroma::is_color(text) || is_one_of(text, &PAGE_COLORS) || is_color_function(text)
}

/// Whether a text is a length that is not negative, or a number, which counts pixels.
pub(super) fn is_width(text: &str) -> bool {
    number(text, &UNITS).is_some_and(|number| number >= 0.0) || is_calculated(text)
}

/// Whether a text is a length or a number, which counts pixels.
pub(super) fn is_length(text: &str) -> bool {
    number(text, &UNITS).is_some() || is_calculated(text)
}

/// Whether a text is a pattern of dashes.
pub(super) fn is_dashes(text: &str) -> bool {
    text.eq_ignore_ascii_case("none")
        || text
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|part| !part.is_empty())
            .all(is_width)
}

/// Whether a text is a part of the whole: a number or a percentage.
pub(super) fn is_opacity(text: &str) -> bool {
    number(text, &["%"]).is_some() || is_calculated(text)
}

/// Whether a text is the form of a line's end.
pub(super) fn is_line_cap(text: &str) -> bool {
    is_one_of(text, &["butt", "round", "square"])
}

/// Whether a text says which lines a text has.
pub(super) fn is_decoration(text: &str) -> bool {
    parts(text, |c| c.is_ascii_whitespace()).is_some_and(|parts| {
        parts
            .iter()
            .all(|part| is_one_of(part, &DECORATIONS) || is_width(part) || is_color(part))
    })
}

fn is_one_of(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.eq_ignore_ascii_case(word))
}

/// The number in a text that ends with one of `units` or with none.
fn number(text: &str, units: &[&str]) -> Option<f64> {
    let digits = units
        .iter()
        .find_map(|unit| {
            let at = text.len().checked_sub(unit.len())?;
            let (number, end) = text.split_at_checked(at)?;
            end.eq_ignore_ascii_case(unit).then_some(number)
        })
        .unwrap_or(text);
    let starts = digits.trim_start_matches(['+', '-']);
    if !starts.starts_with(|c: char| c == '.' || c.is_ascii_digit()) {
        return None;
    }
    digits
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
}

/// Whether a text is a length that the browser calculates.
fn is_calculated(text: &str) -> bool {
    let Some((name, arguments)) = function(text) else {
        return false;
    };
    let is_part = |byte: u8| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b' ' | b'+' | b'-' | b'*' | b'/' | b'.' | b'%' | b'(' | b')'
            )
    };
    match name {
        "calc" => arguments.bytes().all(is_part),
        "var" => is_variable(arguments, is_length),
        _ => false,
    }
}

fn is_color_function(text: &str) -> bool {
    let Some((name, arguments)) = function(text) else {
        return false;
    };
    match name {
        "rgb" | "rgba" | "hsl" | "hsla" | "hwb" | "lab" | "lch" | "oklab" | "oklch" => {
            are_channels(arguments)
        }
        "color" => arguments
            .trim()
            .split_once(|c: char| c.is_ascii_whitespace())
            .is_some_and(|(space, channels)| is_one_of(space, &SPACES) && are_channels(channels)),
        "color-mix" => parts(arguments, |c| c == ',').is_some_and(|parts| {
            matches!(parts.as_slice(), [method, one, other]
                if method.starts_with("in ") && is_mixed(one) && is_mixed(other))
        }),
        "light-dark" => parts(arguments, |c| c == ',').is_some_and(
            |parts| matches!(parts.as_slice(), [light, dark] if is_color(light) && is_color(dark)),
        ),
        "var" => is_variable(arguments, is_color),
        _ => false,
    }
}

/// Whether a text is three or four channels of a color.
fn are_channels(text: &str) -> bool {
    let channels: Vec<&str> = text
        .split(|c: char| matches!(c, ',' | '/') || c.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    (3..=4).contains(&channels.len())
        && channels.iter().all(|channel| {
            channel.eq_ignore_ascii_case("none") || number(channel, &CHANNEL_UNITS).is_some()
        })
}

/// Whether a text is a color of a mixture, which can have a percentage.
fn is_mixed(text: &str) -> bool {
    let is_share = |part: &str| part.ends_with('%') && number(part, &["%"]).is_some();
    parts(text, |c| c.is_ascii_whitespace()).is_some_and(|parts| match parts.as_slice() {
        [color] => is_color(color),
        [one, other] => (is_color(one) && is_share(other)) || (is_share(one) && is_color(other)),
        _ => false,
    })
}

/// Whether a text is the name of a custom property, with a value to fall back to that `is_value`
/// takes.
fn is_variable(text: &str, is_value: Check) -> bool {
    let (name, fallback) = match text.split_once(',') {
        Some((name, fallback)) => (name.trim(), Some(fallback.trim())),
        None => (text.trim(), None),
    };
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    name.len() > 2
        && name.starts_with("--")
        && name.bytes().all(is_part)
        && fallback.is_none_or(is_value)
}

/// The name of a function and its arguments.
fn function(text: &str) -> Option<(&str, &str)> {
    text.strip_suffix(')')?.split_once('(')
}

/// The parts of a text between the separators that stand outside of brackets, without the blanks
/// around them and without empty ones. `None` when a bracket has no other one.
fn parts(text: &str, is_separator: fn(char) -> bool) -> Option<Vec<&str>> {
    let mut depth = 0_usize;
    let mut found = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ if depth == 0 && is_separator(c) => {
                found.push(&text[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    found.push(&text[start..]);
    let parts = found
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty());
    (depth == 0).then(|| parts.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_what_css_reads_as_one() {
        for color in [
            "#f90",
            "#f908",
            "#FFF5AD",
            "#fff5ad80",
            "red",
            "RebeccaPurple",
            "transparent",
            "currentColor",
            "Canvas",
            "rgb(1, 2, 3)",
            "rgba(1, 2, 3, .5)",
            "rgb(1 2 3 / 50%)",
            "hsl(120deg 50% 50%)",
            "oklch(0.7 0.1 200 / none)",
            "color(display-p3 1 0 0)",
            "color-mix(in srgb, red 20%, 30% rgb(1 2 3))",
            "color-mix(in oklch longer hue, red, var(--brand))",
            "light-dark(#fff, light-dark(red, blue))",
            "var(--brand)",
            "var(--brand, hsl(1 2% 3%))",
        ] {
            assert!(is_color(color), "{color}");
        }
        for text in [
            "",
            "#12345",
            "#1234567",
            "#ggg",
            "reddish",
            "none",
            "12px",
            "rgb(1, 2)",
            "oklch(1 2 3 4 5)",
            "oklch(a b c)",
            "oklch(1 2 3",
            "color(nowhere 1 0 0)",
            "color(srgb)",
            "color-mix(red, blue)",
            "color-mix(in srgb, red, 20%)",
            "color-mix(in srgb, red 1% 2%, blue)",
            "color-mix(in srgb, red), blue)",
            "light-dark(red)",
            "url(#a)",
            "var(brand)",
            "var(--)",
            "var(--a b)",
            "var(--a, url(#a))",
        ] {
            assert!(!is_color(text), "{text}");
        }
    }

    #[test]
    fn the_other_values_are_checked_by_their_property() {
        for (check, right, wrong) in [
            (
                is_width as Check,
                &[
                    "2",
                    "2px",
                    ".5EM",
                    "1e1px",
                    "calc(1px * (2 + 1))",
                    "var(--w, 2px)",
                ][..],
                &[
                    "",
                    "px",
                    "-2px",
                    "2 px",
                    "2xx",
                    "wide",
                    "inf",
                    "calc(1px;)",
                    "min(1px)",
                ][..],
            ),
            (is_length, &["-2px", "+3%"], &["--3px", "é"]),
            (
                is_dashes,
                &["none", "5", "5 2", "5px, 2px"],
                &["5 -2", "dotted"],
            ),
            (is_opacity, &["0.5", "50%"], &["50px", "half"]),
            (is_line_cap, &["round", "BUTT"], &["pointed"]),
            (
                is_decoration,
                &["none", "underline", "underline wavy rgb(1, 2, 3) 2px"],
                &["under", "underline url(#a)"],
            ),
        ] {
            for text in right {
                assert!(check(text), "{text}");
            }
            for text in wrong {
                assert!(!check(text), "{text}");
            }
        }
    }
}
