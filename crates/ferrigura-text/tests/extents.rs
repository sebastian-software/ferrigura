//! The box `getBBox` gives a line of SVG text, against Chromium: the union of each run's advance
//! and each glyph's outline, from the `extents` section of `fixtures/chromium.json`.

mod support;

use ferrigura_text::measure::render_scope;
use ferrigura_text::{
    Run, layout_width, measure, measure_box, measure_line_box, measure_line_metrics,
};
use serde_json::Value;
use support::{chromium, entries, face_for, number, size_of, style_of, text_of};

/// The largest difference allowed between a box or an advance here and in Chromium. Chromium
/// reports boxes as float32 values, so they agree to far better than a thousandth of a pixel.
const TOLERANCE: f64 = 0.001;

/// The runs of a fixture request, each in its face.
fn runs_of(entry: &Value) -> Vec<(String, &'static ferrigura_text::Face)> {
    entry["parts"]
        .as_array()
        .expect("request has parts")
        .iter()
        .map(|part| (text_of(part).to_owned(), face_for(style_of(part))))
        .collect()
}

/// The offset of the anchor point from the start of the line, for a line of advance `width`.
fn anchor_shift(anchor: &str, width: f64) -> f64 {
    match anchor {
        "start" => 0.0,
        "middle" => -width / 2.0,
        "end" => -width,
        other => panic!("unknown anchor {other}"),
    }
}

#[test]
fn lines_have_the_boxes_and_advances_chromium_gives_them() {
    let reference = chromium();
    let requests = entries(&reference, "extents");
    let mut failures = Vec::new();
    let mut overhanging = 0;
    for entry in &requests {
        let size = size_of(entry);
        let anchor = entry["anchor"].as_str().expect("request has an anchor");
        let runs = runs_of(entry);
        let borrowed: Vec<Run<'_, '_>> =
            runs.iter().map(|(text, face)| Run { text, face }).collect();

        // The advance of the line, the sum of the runs' advances snapped to the layout unit.
        let mut advance = 0.0;
        for (text, face) in &runs {
            advance += layout_width(measure(face, text, size).expect("run measures"));
        }
        let extent = measure_line_box(&borrowed, size).expect("line measures");
        let (combined_advance, combined_extent) =
            measure_line_metrics(&borrowed, size).expect("line metrics");
        assert_eq!(combined_advance, advance, "combined advance for {runs:?}");
        assert_eq!(combined_extent, extent, "combined extent for {runs:?}");
        let x = anchor_shift(anchor, advance) + extent.left;
        let width = extent.width();

        let expected_x = number(entry, "x");
        let expected_width = number(entry, "width");
        let expected_length = number(entry, "computedLength");
        let text = runs
            .iter()
            .map(|(text, _)| text.as_str())
            .collect::<String>();
        let label = format!("{text:?} at {size} px, {anchor}");
        if (advance - expected_length).abs() > TOLERANCE {
            failures.push(format!("{label}: advance {advance} vs {expected_length}"));
        }
        if (x - expected_x).abs() > TOLERANCE || (width - expected_width).abs() > TOLERANCE {
            failures.push(format!(
                "{label}: box x {x} width {width} vs {expected_x} and {expected_width}"
            ));
        }
        // The advance-only box, which is what a box of the advances alone would give.
        if (expected_width - advance).abs() > 0.01 {
            overhanging += 1;
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} lines differ from Chromium:\n{}",
        failures.len(),
        requests.len(),
        failures.join("\n")
    );
    // The requests must include lines whose ink reaches past their advance, or the test proves
    // nothing about the ink.
    assert!(
        overhanging > 300,
        "only {overhanging} of {} requests have a box wider than their advance",
        requests.len()
    );
}

#[test]
fn a_single_run_has_the_box_of_its_glyphs_and_advance() {
    let reference = chromium();
    for entry in entries(&reference, "extents") {
        let parts = entry["parts"].as_array().expect("request has parts");
        if parts.len() != 1 {
            continue;
        }
        let text = text_of(&parts[0]);
        let face = face_for(style_of(&parts[0]));
        let size = size_of(&entry);
        let expected_width = number(&entry, "width");
        // A render keeps the shaped run, so the second box at a size reads the edges that the
        // first box, at another size, left with it.
        render_scope(|| {
            measure_box(face, text, size * 3.0).expect("box measures");
            for _ in 0..2 {
                let found = measure_box(face, text, size).expect("box measures");
                assert!(
                    (found.width() - expected_width).abs() <= TOLERANCE,
                    "{text:?} {} at {size} px: width {} vs {expected_width}",
                    style_of(&parts[0]),
                    found.width()
                );
            }
        });
    }
}

/// The outlines are in font units, so a size that is a power of two larger or smaller scales the
/// edges of the ink without rounding. The advance is snapped to 1/64 px, so it scales up to that.
#[test]
fn a_box_scales_to_sizes_far_from_the_drawn_ones() {
    let face = face_for("sans-italic");
    // The ink of these reaches past the advance, on the left and on the right.
    let drawn = measure_box(face, "jf", 16.0).expect("box measures");
    assert!(drawn.left < 0.0 && drawn.right > measure(face, "jf", 16.0).expect("measures"));
    for text in ["jf", "j", "f", "A\u{2192}j", " "] {
        let drawn = measure_box(face, text, 16.0).expect("box measures");
        for power in [-60, -40, 40, 60] {
            let factor = 2.0_f64.powi(power);
            let found = measure_box(face, text, 16.0 * factor).expect("box measures");
            assert_eq!(found.left, drawn.left * factor, "{text:?} at 2^{power}");
            assert!(
                (found.right - drawn.right * factor).abs() <= factor.max(1.0) / 64.0,
                "{text:?} at 2^{power}: right {} vs {}",
                found.right,
                drawn.right * factor
            );
        }
    }
}
