// SPDX-License-Identifier: MPL-2.0 AND MIT
// CSS alpha follows mazznoer/csscolorparser 0.2.0, parser.go, param.go and utils.go.

use crate::geometry::source_mul_add;

use crate::layout_graph::object_lookup_key;

mod calc;

const MAX_NESTING: u8 = 32;

pub(super) fn alpha(raw: &str) -> Option<u8> {
    let normalized = object_lookup_key(raw.trim());
    let value = parse(&normalized, 0)?.clamp(0.0, 1.0);
    Some(source_mul_add(value, 255.0, 0.5) as u8)
}

fn parse(raw: &str, depth: u8) -> Option<f64> {
    if depth > MAX_NESTING {
        return None;
    }
    if raw == "transparent" {
        return Some(0.0);
    }
    if named_color(raw) {
        return Some(1.0);
    }
    if let Some(hex) = raw.strip_prefix('#') {
        return hex_alpha(hex);
    }
    if let Some(alpha) = hex_alpha(raw) {
        return Some(alpha);
    }

    let (function, tail) = raw.split_once('(')?;
    let function = function.trim();
    let arguments = tail.strip_suffix(')')?;
    let channels = match function {
        "rgb" | "rgba" | "color" => ["r", "g", "b"],
        "hsl" | "hsla" => ["h", "s", "l"],
        "hwb" | "hwba" => ["h", "w", "b"],
        "hsv" => ["h", "s", "v"],
        "oklab" | "lab" => ["l", "a", "b"],
        "oklch" | "lch" => ["l", "c", "h"],
        _ => return None,
    };
    absolute(function, Arguments(arguments))
        .or_else(|| relative(function, channels, Arguments(arguments), depth))
}

fn hex_alpha(hex: &str) -> Option<f64> {
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 | 6 => Some(1.0),
        4 => Some(f64::from(u8::from_str_radix(&hex[3..], 16).ok()? * 17) / 255.0),
        8 => Some(f64::from(u8::from_str_radix(&hex[6..], 16).ok()?) / 255.0),
        _ => None,
    }
}

fn absolute(function: &str, mut input: Arguments<'_>) -> Option<f64> {
    input.space();
    if function == "color" {
        let kind = input.value()?;
        if !matches!(kind, "srgb" | "srgb-linear" | "xyz-d50" | "xyz-d65" | "xyz") {
            return None;
        }
        input.space();
    }
    let components = input.components(true)?;
    for (axis, component) in components.into_iter().enumerate() {
        if angle_channel(function, axis) {
            angle(component)?;
        } else {
            fraction(component)?;
        }
    }
    let separated = input.space();
    if input.0.is_empty() {
        return Some(1.0);
    }
    if !input.take_separator(b",/") && !separated {
        return None;
    }
    let alpha = fraction(input.value()?)?.clamp(0.0, 1.0);
    input.0.is_empty().then_some(alpha)
}

fn relative(
    function: &str,
    mut channels: [&str; 3],
    mut input: Arguments<'_>,
    depth: u8,
) -> Option<f64> {
    if function == "hsv" {
        return None;
    }
    input.space();
    if input.value()? != "from" || !input.space() {
        return None;
    }
    let origin = parse(input.value()?, depth + 1)?;
    if !input.space() {
        return None;
    }
    let mut clamp_alpha = !matches!(function, "rgb" | "rgba");
    if function == "color" {
        let space = input.value()?;
        clamp_alpha = space != "srgb";
        channels = match space {
            "srgb" | "srgb-linear" => channels,
            "xyz-d50" | "xyz-d65" | "xyz" => ["x", "y", "z"],
            _ => return None,
        };
        input.space();
    }

    let components = input.components(false)?;
    for (axis, component) in components.into_iter().enumerate() {
        if channels.contains(&component) {
            continue;
        }
        let (_, percentage) = calc::component(component, origin)?;
        if angle_channel(function, axis) && percentage {
            return None;
        }
    }
    input.space();
    let mut result = origin;
    if !input.0.is_empty() {
        if !input.take_separator(b"/") {
            return None;
        }
        (result, _) = calc::component(input.value()?, origin)?;
        input.space();
    }
    if clamp_alpha {
        result = result.clamp(0.0, 1.0);
    }
    input.0.is_empty().then_some(result)
}

fn angle_channel(function: &str, axis: usize) -> bool {
    axis == 0 && matches!(function, "hsl" | "hsla" | "hwb" | "hwba" | "hsv")
        || axis == 2 && matches!(function, "lch" | "oklch")
}

fn angle(value: &str) -> Option<f64> {
    if value == "none" {
        return Some(0.0);
    }
    let raw = ["turn", "grad", "deg", "rad"]
        .into_iter()
        .find_map(|unit| value.strip_suffix(unit))
        .unwrap_or(value);
    float(raw.trim())
}

fn fraction(value: &str) -> Option<f64> {
    if value == "none" {
        return Some(0.0);
    }
    if let Some(raw) = value.strip_suffix('%') {
        return Some(float(raw.trim())? / 100.0);
    }
    float(value)
}

pub(super) fn float(value: &str) -> Option<f64> {
    if value.as_bytes().contains(&b'_') {
        let bytes = value.as_bytes();
        if !bytes.iter().enumerate().all(|(i, &byte)| {
            byte != b'_'
                || i > 0
                    && i + 1 < bytes.len()
                    && bytes[i - 1].is_ascii_digit()
                    && bytes[i + 1].is_ascii_digit()
        }) {
            return None;
        }
        return float(&value.replace('_', ""));
    }
    let number: f64 = value.parse().ok()?;
    if number.is_infinite()
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "inf" | "+inf" | "-inf" | "infinity" | "+infinity" | "-infinity"
        )
    {
        return None;
    }
    Some(number)
}

struct Arguments<'a>(&'a str);

impl<'a> Arguments<'a> {
    fn space(&mut self) -> bool {
        let remaining = self
            .0
            .trim_start_matches(|c: char| c.is_ascii() && calc::is_space(c as u8));
        let consumed = self.0.len() != remaining.len();
        self.0 = remaining;
        consumed
    }

    fn take_separator(&mut self, choices: &[u8]) -> bool {
        let original = self.0;
        self.space();
        if self
            .0
            .as_bytes()
            .first()
            .is_some_and(|byte| choices.contains(byte))
        {
            self.0 = &self.0[1..];
            self.space();
            true
        } else {
            self.0 = original;
            false
        }
    }

    fn components(&mut self, commas: bool) -> Option<[&'a str; 3]> {
        let first = self.value()?;
        let second = self.separated_value(commas)?;
        let third = self.separated_value(commas)?;
        Some([first, second, third])
    }

    fn separated_value(&mut self, commas: bool) -> Option<&'a str> {
        let spaces = self.space();
        if commas && self.take_separator(b",") || spaces {
            self.value()
        } else {
            None
        }
    }

    fn value(&mut self) -> Option<&'a str> {
        let mut depth: usize = 0;
        let mut end = self.0.len();
        for (index, byte) in self.0.bytes().enumerate() {
            match byte {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                byte if depth == 0 && (calc::is_space(byte) || matches!(byte, b',' | b'/')) => {
                    end = index;
                    break;
                }
                _ => {}
            }
        }
        if end == 0 {
            return None;
        }
        let value = &self.0[..end];
        self.0 = &self.0[end..];
        Some(value)
    }
}

fn named_color(value: &str) -> bool {
    const NAMES: &[&str] = &[
        "aliceblue",
        "antiquewhite",
        "aqua",
        "aquamarine",
        "azure",
        "beige",
        "bisque",
        "black",
        "blanchedalmond",
        "blue",
        "blueviolet",
        "brown",
        "burlywood",
        "cadetblue",
        "chartreuse",
        "chocolate",
        "coral",
        "cornflowerblue",
        "cornsilk",
        "crimson",
        "cyan",
        "darkblue",
        "darkcyan",
        "darkgoldenrod",
        "darkgray",
        "darkgreen",
        "darkgrey",
        "darkkhaki",
        "darkmagenta",
        "darkolivegreen",
        "darkorange",
        "darkorchid",
        "darkred",
        "darksalmon",
        "darkseagreen",
        "darkslateblue",
        "darkslategray",
        "darkslategrey",
        "darkturquoise",
        "darkviolet",
        "deeppink",
        "deepskyblue",
        "dimgray",
        "dimgrey",
        "dodgerblue",
        "firebrick",
        "floralwhite",
        "forestgreen",
        "fuchsia",
        "gainsboro",
        "ghostwhite",
        "gold",
        "goldenrod",
        "gray",
        "green",
        "greenyellow",
        "grey",
        "honeydew",
        "hotpink",
        "indianred",
        "indigo",
        "ivory",
        "khaki",
        "lavender",
        "lavenderblush",
        "lawngreen",
        "lemonchiffon",
        "lightblue",
        "lightcoral",
        "lightcyan",
        "lightgoldenrodyellow",
        "lightgray",
        "lightgreen",
        "lightgrey",
        "lightpink",
        "lightsalmon",
        "lightseagreen",
        "lightskyblue",
        "lightslategray",
        "lightslategrey",
        "lightsteelblue",
        "lightyellow",
        "lime",
        "limegreen",
        "linen",
        "magenta",
        "maroon",
        "mediumaquamarine",
        "mediumblue",
        "mediumorchid",
        "mediumpurple",
        "mediumseagreen",
        "mediumslateblue",
        "mediumspringgreen",
        "mediumturquoise",
        "mediumvioletred",
        "midnightblue",
        "mintcream",
        "mistyrose",
        "moccasin",
        "navajowhite",
        "navy",
        "oldlace",
        "olive",
        "olivedrab",
        "orange",
        "orangered",
        "orchid",
        "palegoldenrod",
        "palegreen",
        "paleturquoise",
        "palevioletred",
        "papayawhip",
        "peachpuff",
        "peru",
        "pink",
        "plum",
        "powderblue",
        "purple",
        "rebeccapurple",
        "red",
        "rosybrown",
        "royalblue",
        "saddlebrown",
        "salmon",
        "sandybrown",
        "seagreen",
        "seashell",
        "sienna",
        "silver",
        "skyblue",
        "slateblue",
        "slategray",
        "slategrey",
        "snow",
        "springgreen",
        "steelblue",
        "tan",
        "teal",
        "thistle",
        "tomato",
        "turquoise",
        "violet",
        "wheat",
        "white",
        "whitesmoke",
        "yellow",
        "yellowgreen",
    ];
    NAMES.binary_search(&value).is_ok()
}
