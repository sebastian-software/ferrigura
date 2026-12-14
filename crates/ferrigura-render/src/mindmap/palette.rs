//! The automatic branch colors of the default mindmap.

use std::f64::consts::PI;

pub(super) struct Branch {
    pub(super) text: String,
    pub(super) fill: String,
    pub(super) line: String,
}

/// Space the branches evenly around the OKLCH hue circle, starting at teal.
pub(super) fn branch(index: usize, count: usize, dark: bool) -> Branch {
    let count = count.max(1);
    let index = index % count;
    let hue = (165.0 - index as f64 * 360.0 / count as f64 + 360.0) % 360.0;
    let (sin, cos) = ferrigura_jsmath::sin_cos(hue * PI / 180.0);
    let color = |lightness, chroma| oklch(lightness, chroma, sin, cos);

    if dark {
        Branch {
            text: color(0.88, 0.09),
            fill: color(0.32, 0.058),
            line: color(0.69, 0.15),
        }
    } else {
        Branch {
            text: color(0.46, 0.149),
            fill: color(0.947, 0.041),
            line: color(0.555, 0.165),
        }
    }
}

fn oklch(lightness: f64, mut chroma: f64, sin: f64, cos: f64) -> String {
    let cube = |value: f64| value * value * value;
    loop {
        let a = chroma * cos;
        let b = chroma * sin;
        let l = cube(lightness + 0.3963377774 * a + 0.2158037573 * b);
        let m = cube(lightness - 0.1055613458 * a - 0.0638541728 * b);
        let s = cube(lightness - 0.0894841775 * a - 1.291485548 * b);
        let linear = [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
        ];
        if linear.iter().all(|value| (0.0..=1.0).contains(value)) {
            let [r, g, b] = linear.map(srgb_byte);
            return format!("#{r:02x}{g:02x}{b:02x}");
        }
        // Bring the color into the sRGB gamut without moving its lightness or hue.
        chroma *= 0.96;
    }
}

fn srgb_byte(linear: f64) -> u8 {
    let encoded = if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * ferrigura_jsmath::pow(linear, 1.0 / 2.4) - 0.055
    };
    (255.0 * encoded).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_branch_colors_match_the_study() {
        let expected = [
            ("#05684b", "#d5f7e7", "#0b8862"),
            ("#774f05", "#feead0", "#99680a"),
            ("#8e2b6b", "#fee5f2", "#b24289"),
            ("#0456a8", "#e3efff", "#1e72d0"),
        ];
        for (index, expected) in expected.into_iter().enumerate() {
            let Branch { text, fill, line } = branch(index, 4, false);
            assert_eq!((text.as_str(), fill.as_str(), line.as_str()), expected);
        }

        let Branch { text, fill, line } = branch(12, 13, false);
        assert_eq!(
            (text.as_str(), fill.as_str(), line.as_str()),
            ("#056564", "#cff7f5", "#0b8482")
        );
    }

    #[test]
    fn branch_colors_remain_readable_across_the_hue_circle() {
        for (dark, background, text_min, line_min) in
            [(false, "#ffffff", 5.5, 4.0), (true, "#12141a", 8.5, 6.0)]
        {
            for index in 0..360 {
                let Branch { text, fill, line } = branch(index, 360, dark);
                assert!(contrast(&text, &fill) >= text_min, "{text} on {fill}");
                assert!(
                    contrast(&line, background) >= line_min,
                    "{line} on {background}"
                );
            }
        }
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn luminance(color: &str) -> f64 {
        let channel = |start: usize| {
            let value = u8::from_str_radix(&color[start..start + 2], 16).unwrap();
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ferrigura_jsmath::pow((value + 0.055) / 1.055, 2.4)
            }
        };
        0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
    }
}
