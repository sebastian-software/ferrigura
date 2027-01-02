//! Real renderer output for the browser's per-design alias experiment.
use ferrigura::{FontStyle, FontWeight, RenderOptions, Renderer, Value};

#[test]
#[ignore = "exports fixtures for the host font alias browser comparison"]
fn export_font_alias_browser_fixtures() {
    let font_dir = format!(
        "{}/crates/ferrigura-text/tests/fixtures/defaults/fonts",
        env!("CARGO_MANIFEST_DIR")
    );
    let config = Value::from(serde_json::json!({
        "fontFamily": "Fixture",
        "sequence": { "messageFontWeight": 550 }
    }));
    let mut builder = Renderer::builder(&config).with_all();
    for (family, file, weight, style) in [
        (
            "Fixture",
            "FerriguraSans-Variable.ttf",
            400,
            FontStyle::Normal,
        ),
        (
            "Fixture",
            "FerriguraSans-Variable.ttf",
            700,
            FontStyle::Normal,
        ),
        (
            "Fixture",
            "FerriguraSans-VariableItalic.ttf",
            400,
            FontStyle::Italic,
        ),
        (
            "Fixture",
            "FerriguraSans-VariableItalic.ttf",
            700,
            FontStyle::Italic,
        ),
        (
            "Arrows",
            "NotoSansMath-Regular-Arrows.ttf",
            500,
            FontStyle::Normal,
        ),
        (
            "Emoji",
            "TwemojiMozilla-COLRv0-Emoji.ttf",
            300,
            FontStyle::Normal,
        ),
    ] {
        builder = builder
            .font_file_face(
                family,
                format!("{font_dir}/{file}"),
                FontWeight::Number(weight),
                style,
            )
            .unwrap();
    }
    let renderer = builder.font_fallbacks(["Emoji", "Arrows"]).build();
    let cases = [
        ("sequence", "sequenceDiagram\n A->>B: Plain e\u{301} ↨ 😀"),
        ("plain", "flowchart LR\n A[Plain e\u{301} ↨ 😀] --> B[Next]"),
        (
            "markdown",
            "flowchart LR\n A[\"`Plain **bold** and *italic* e\u{301} ↨ 😀`\"] --> B[Next]",
        ),
    ];
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/font-alias-browser");
    std::fs::create_dir_all(&directory).unwrap();
    for (name, text) in cases {
        let svg = renderer
            .render_with(
                text,
                &RenderOptions {
                    id: Some("alias-check".to_owned()),
                    ..RenderOptions::default()
                },
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        std::fs::write(directory.join(format!("{name}.svg")), svg).unwrap();
    }

    // The test-only subset has no glyph-zero outline and still supplies its original advance.
    let mut fonts = ferrigura::FontRegistry::new();
    fonts
        .register(
            "Fixture",
            super::SANS.to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    let face = fonts
        .resolve("Fixture", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let blank = ferrigura_text::subset_face(&face, "A ").unwrap();
    for (name, font) in [
        ("truetype", super::SANS),
        ("cff", super::CFF),
        ("blank", blank.as_slice()),
    ] {
        let svg = super::renderer(font)
            .render("flowchart LR\n A[漢]")
            .unwrap();
        std::fs::write(directory.join(format!("missing-{name}.svg")), svg).unwrap();
        let advance = ferrigura_text::measure_data(font, "漢", 1.0).unwrap();
        std::fs::write(
            directory.join(format!("missing-{name}.advance")),
            advance.to_string(),
        )
        .unwrap();
    }
    let source = "quadrantChart\n x-axis Reach -->";
    let default_svg = ferrigura::render(source, &ferrigura::Value::empty_object()).unwrap();
    std::fs::write(directory.join("default-quadrant.svg"), default_svg).unwrap();
    let svg = super::renderer(super::CFF).render(source).unwrap();
    std::fs::write(directory.join("missing-quadrant.svg"), svg).unwrap();
}
