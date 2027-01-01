//! Supplied local files must determine both layout and the fonts named by the SVG.

use ferrigura::{FontSource, FontStyle, FontWeight, RenderOptions, Renderer, Value};

// These source-selection tests need a single fixed weight even when labels request bold.
const STATIC_SANS: &[u8] =
    include_bytes!("../../ferrigura-text/tests/fixtures/lexica/LexicaUltralegible-Regular.ttf");
const SANS: &[u8] =
    include_bytes!("../../ferrigura-text/tests/fixtures/defaults/fonts/FerriguraSans-Variable.ttf");
const MONO: &[u8] = include_bytes!(
    "../../ferrigura-text/tests/fixtures/defaults/fonts/AtkinsonHyperlegibleMono-Regular.ttf"
);
const ARROWS: &[u8] = include_bytes!(
    "../../ferrigura-text/tests/fixtures/defaults/fonts/NotoSansMath-Regular-Arrows.ttf"
);
const CFF: &[u8] = include_bytes!("../../ferrigura-text/tests/fixtures/SourceCodePro-Regular.otf");

fn renderer(bytes: &[u8]) -> Renderer {
    Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Fixture", bytes.to_vec())
        .unwrap()
        .build()
}

fn view_box(svg: &str) -> String {
    roxmltree::Document::parse(svg)
        .unwrap()
        .root_element()
        .attribute("viewBox")
        .unwrap()
        .to_owned()
}

#[test]
fn supplied_same_alias_fonts_change_unified_markdown_and_custom_layout() {
    let sans = renderer(SANS);
    let mono = renderer(MONO);
    let options = RenderOptions {
        id: Some("same".into()),
        ..RenderOptions::default()
    };
    for text in [
        "flowchart LR\n A[AVATAR width]",
        "flowchart LR\n A[\"`**AVATAR** *width*`\"]",
        "pie\n \"AVATAR width\": 1\n \"i\": 2",
    ] {
        let first = sans.render_with(text, &options).unwrap();
        let second = mono.render_with(text, &options).unwrap();
        assert_ne!(view_box(&first), view_box(&second), "{text}");
        assert!(first.contains("font-synthesis:none"));
        assert!(second.contains("--fg-font-"));
    }
}

#[test]
fn concurrent_renderers_keep_same_alias_bytes_and_svg_identities_isolated() {
    let first = renderer(SANS);
    let second = renderer(MONO);
    let text = "flowchart LR\n A[AVATAR]-->B[width]";
    let expected_first = first.render(text).unwrap();
    let expected_second = second.render(text).unwrap();
    let first_id = roxmltree::Document::parse(&expected_first)
        .unwrap()
        .root_element()
        .attribute("id")
        .unwrap()
        .to_owned();
    let second_id = roxmltree::Document::parse(&expected_second)
        .unwrap()
        .root_element()
        .attribute("id")
        .unwrap()
        .to_owned();
    assert_ne!(first_id, second_id);
    std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            for _ in 0..8 {
                assert_eq!(first.render(text).unwrap(), expected_first);
            }
        });
        let b = scope.spawn(|| {
            for _ in 0..8 {
                assert_eq!(second.render(text).unwrap(), expected_second);
            }
        });
        a.join().unwrap();
        b.join().unwrap();
    });
}

#[test]
fn fallback_only_and_mixed_labels_bind_the_original_requested_face() {
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Primary", SANS.to_vec())
        .unwrap()
        .font("Arrows", ARROWS.to_vec())
        .unwrap()
        .font_fallbacks(["Arrows"])
        .build();
    let only = renderer.render("flowchart LR\n A[\"↨\"]").unwrap();
    assert_eq!(only.matches("@font-face{").count(), 2);
    assert!(only.contains("font-family:var(--fg-font-"));
    assert!(only.contains("font-synthesis:none"));
    let mixed = renderer.render("flowchart LR\n A[\"AV ↨ AV\"]").unwrap();
    assert_eq!(mixed.matches("@font-face{").count(), 2);
}

#[test]
fn fallback_chains_belong_to_each_renderer() {
    let builder = || {
        Renderer::builder(&Value::empty_object())
            .with_all()
            .font("Primary", SANS.to_vec())
            .unwrap()
            .font("Arrows", ARROWS.to_vec())
            .unwrap()
    };
    let with_fallback = builder().font_fallbacks(["Arrows"]).build();
    let without_fallback = builder().build();
    let text = "flowchart LR\n A[\"AV ↨ AV\"]";
    let covered = with_fallback.render(text).unwrap();
    let uncovered = without_fallback.render(text).unwrap();
    assert_eq!(covered.matches("@font-face{").count(), 2);
    assert_eq!(uncovered.matches("@font-face{").count(), 2);
    assert!(uncovered.contains("fg-notdef-"));
    assert!(!covered.contains("fg-notdef-"));
    assert_ne!(covered, uncovered);
    assert_eq!(with_fallback.render(text).unwrap(), covered);
    assert_eq!(without_fallback.render(text).unwrap(), uncovered);
}

#[test]
fn missing_glyph_warnings_follow_visible_text_and_font_output() {
    let renderer = renderer(SANS);
    for source in [
        "flowchart LR\n A[\"漢漢\"]\n %% 未",
        "flowchart LR\n A[\"`**漢漢**`\"]",
        "sequenceDiagram\n A->>B: 漢漢",
        "gantt\n dateFormat YYYY-MM-DD\n todayMarker off\n 漢漢 :2026-01-01, 1d",
        "mindmap\n root((漢漢))",
        "quadrantChart\n title 漢漢",
        "xychart\n title \"漢漢\"\n bar [1, 2]",
        "pie\n \"漢漢\": 1",
        "json\n{\"漢漢\": 1}",
        "yaml\n漢漢: 1",
    ] {
        let (embedded, warnings) = renderer
            .render_with_warnings(source, &RenderOptions::default(), None)
            .unwrap_or_else(|error| panic!("{source}: {error}"));
        assert_eq!(warnings.len(), 1, "{source}: {warnings:?}");
        assert_eq!(warnings[0].character, '漢');
        assert_eq!(warnings[0].family, "Fixture");
        let document = roxmltree::Document::parse(&embedded).unwrap();
        assert!(
            document.descendants().any(|node| node
                .attribute("aria-label")
                .is_some_and(|label| label.trim() == "漢漢")),
            "{source}"
        );
        assert!(embedded.contains("fg-notdef-"));
        assert_eq!(renderer.render(source).unwrap(), embedded);

        let options = RenderOptions {
            no_embed_fonts: true,
            ..RenderOptions::default()
        };
        let (external, external_warnings) = renderer
            .render_with_warnings(source, &options, None)
            .unwrap();
        assert_eq!(warnings, external_warnings);
        assert!(!external.contains("data:font/"));
        assert!(!external.contains("fg-notdef-"));
        assert!(external.contains("漢漢"));
    }
}

#[test]
fn facade_registry_preflights_known_label_text() {
    let mut fonts = ferrigura::FontRegistry::new();
    fonts
        .register(
            "Primary",
            SANS.to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    fonts
        .register(
            "Arrows",
            ARROWS.to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    fonts.set_fallbacks(["Arrows"]);
    let face = fonts
        .resolve("Primary", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let missing = ferrigura::FontRegistry::missing_glyphs(&face, "A ↨ 漢");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].character, '漢');
    assert_eq!(missing[0].family, "Primary");
}

#[test]
fn missing_registered_primary_names_fail_with_registration_guidance() {
    let config = Value::from(serde_json::json!({"fontFamily":"Unregistered"}));
    let renderer = Renderer::builder(&config)
        .with_all()
        .font("Fixture", SANS.to_vec())
        .unwrap()
        .build();
    let error = renderer.render("flowchart LR\n A[AV]").unwrap_err();
    let source = std::error::Error::source(&error).unwrap();
    assert!(source.is::<ferrigura_text::TextError>());
    assert_eq!(error.to_string(), format!("text: {source}"));
    assert_eq!(
        source.to_string(),
        r#"possible label at 2:4: no registered font matches "Unregistered". Register a matching font or choose a registered family."#
    );
    assert_eq!(
        source.source().unwrap().to_string(),
        r#"no registered font matches "Unregistered". Register a matching font or choose a registered family."#
    );
}

#[test]
fn supplied_weight_and_style_fallbacks_keep_distinct_measured_designs() {
    let mut fonts = ferrigura::FontRegistry::new();
    fonts
        .register(
            "Code",
            CFF.to_vec(),
            FontWeight::Number(800),
            FontStyle::Normal,
        )
        .unwrap();
    assert!(
        fonts
            .resolve("Code", FontWeight::Normal, FontStyle::Normal)
            .unwrap()
            .covers('↨')
    );
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font_face(
            "Primary",
            STATIC_SANS.to_vec(),
            FontWeight::Number(600),
            FontStyle::Normal,
        )
        .unwrap()
        .font_face(
            "Fallback",
            ARROWS.to_vec(),
            FontWeight::Number(500),
            FontStyle::Normal,
        )
        .unwrap()
        .font_face(
            "Fallback",
            CFF.to_vec(),
            FontWeight::Number(800),
            FontStyle::Normal,
        )
        .unwrap()
        .font_fallbacks(["Fallback"])
        .build();
    let svg = renderer
        .render("flowchart LR\n A[\"`**↨** *↨* ↨`\"]")
        .unwrap();
    // Inter-word blanks use the primary face; the arrows use two distinct fallback designs.
    assert_eq!(svg.matches("@font-face{").count(), 3);
    assert!(svg.contains("font-weight:500"));
    assert!(svg.contains("font-weight:800"));
}

#[test]
fn a_node_declared_family_measures_and_draws_the_registered_design() {
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Primary", SANS.to_vec())
        .unwrap()
        .font("Other", MONO.to_vec())
        .unwrap()
        .build();
    let styled = renderer
        .render("flowchart LR\n A[AVATAR width]\n style A font-family:Other")
        .unwrap();
    let expected = self::renderer(MONO)
        .render("flowchart LR\n A[AVATAR width]")
        .unwrap();
    assert_eq!(view_box(&styled), view_box(&expected));
}

#[test]
fn a_theme_family_override_uses_its_registered_design() {
    let config = Value::from(serde_json::json!({"themeVariables":{"fontFamily":"Other"}}));
    let renderer = Renderer::builder(&config)
        .with_all()
        .font("Primary", SANS.to_vec())
        .unwrap()
        .font("Other", MONO.to_vec())
        .unwrap()
        .build();
    let actual = renderer.render("flowchart LR\n A[AVATAR width]").unwrap();
    let expected = self::renderer(MONO)
        .render("flowchart LR\n A[AVATAR width]")
        .unwrap();
    assert_eq!(view_box(&actual), view_box(&expected));
}

#[test]
fn an_edge_declared_family_binds_the_design_that_measured_its_label() {
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Primary", SANS.to_vec())
        .unwrap()
        .font("Other", MONO.to_vec())
        .unwrap()
        .build();
    let svg = renderer
        .render("flowchart LR\n A -->|AVATAR| B\n linkStyle 0 font-family:Other")
        .unwrap();
    let mut registry = ferrigura::FontRegistry::new();
    registry
        .register(
            "Other",
            MONO.to_vec(),
            FontWeight::Normal,
            FontStyle::Normal,
        )
        .unwrap();
    let other = registry
        .resolve("Other", FontWeight::Normal, FontStyle::Normal)
        .unwrap();
    let binding = format!("font-family:var({})", other.css_variable().unwrap());
    assert!(svg.contains(&binding), "edge font binding is missing");
}

#[test]
fn sequence_messages_use_the_requested_variable_weight() {
    for weight in [575, 600] {
        let config = Value::from(serde_json::json!({"sequence":{"messageFontWeight":weight}}));
        let svg = Renderer::new(&config)
            .render("sequenceDiagram\n A->>B: AVATAR")
            .unwrap();
        assert!(svg.contains("font-weight:300 700;font-style:normal;"));
        assert!(
            svg.split_once(">AVATAR</text>")
                .unwrap()
                .0
                .rsplit_once("<text ")
                .unwrap()
                .1
                .contains(&format!("font-weight: {weight};"))
        );
    }
}

#[test]
fn sequence_number_role_stays_regular_and_keeps_expected_sizes() {
    let config = Value::from(serde_json::json!({"sequence":{"messageFontWeight":700}}));
    let supplied = Renderer::builder(&config)
        .with_all()
        .font("Fixture", SANS.to_vec())
        .unwrap()
        .font_face(
            "Fixture",
            MONO.to_vec(),
            FontWeight::Bold,
            FontStyle::Normal,
        )
        .unwrap()
        .build();
    let default_renderer = Renderer::new(&config);
    for (index, size) in [(1, "12px"), (1000, "9px"), (100000, "7px")] {
        let text = format!("sequenceDiagram\n autonumber {index}\n A->>B: AVATAR");
        for (renderer, family) in [(&supplied, "inherit"), (&default_renderer, "sans-serif")] {
            let svg = renderer.render(&text).unwrap();
            let doc = roxmltree::Document::parse(&svg).unwrap();
            let number = doc
                .descendants()
                .find(|node| node.attribute("class") == Some("sequenceNumber"))
                .unwrap();
            assert_eq!(number.attribute("font-family"), Some(family));
            assert_eq!(number.attribute("font-size"), Some(size));
        }
    }
}

mod font_alias_browser_fixtures;

fn without_stylesheet(svg: &str) -> (&str, &str) {
    let (before, rest) = svg.split_once("<style>").unwrap();
    let (_, after) = rest.split_once("</style>").unwrap();
    (before, after)
}

#[test]
fn name_only_changes_only_the_stylesheet_across_diagram_types() {
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Host Sans", STATIC_SANS.to_vec())
        .unwrap()
        .font("monospace", MONO.to_vec())
        .unwrap()
        .build();
    for text in [
        "flowchart LR\n A[Alpha] --> B[Beta]",
        "classDiagram\n Alpha --> Beta",
        "stateDiagram-v2\n Alpha --> Beta",
        "erDiagram\n ALPHA ||--o{ BETA : owns",
        "mindmap\n  root((Alpha))\n    Beta",
        "pie\n \"Alpha\": 3",
        "sequenceDiagram\n Alpha->>Beta: Hello",
        "gantt\n dateFormat YYYY-MM-DD\n todayMarker off\n Alpha :a, 2026-01-01, 2d",
        "xychart\n title \"Alpha\"\n x-axis [Alpha, Beta]\n y-axis 0 --> 10\n line [3,7]",
        "quadrantChart\n title Alpha\n x-axis A --> B\n y-axis C --> D\n Beta: [0.3, 0.6]",
        "json\n{\"Alpha\": {\"Beta\": null}}",
        "yaml\nAlpha: {Beta: ~}",
    ] {
        let mut options = RenderOptions {
            id: Some("example".to_owned()),
            now: Some(0),
            ..RenderOptions::default()
        };
        let embedded = renderer.render_with(text, &options).unwrap();
        options.no_embed_fonts = true;
        let named = renderer.render_with(text, &options).unwrap();
        assert!(embedded.contains("@font-face{"), "{text}");
        assert!(named.contains("\"Host Sans\""), "{text}");
        assert!(
            !named.contains("@font-face") && !named.contains("data:font/"),
            "{text}"
        );
        assert_eq!(
            without_stylesheet(&embedded),
            without_stylesheet(&named),
            "{text}"
        );
        let url = "https://example.invalid/host-sans.woff2";
        options.font_sources.push(font_source("Host Sans", url));
        let linked = renderer.render_with(text, &options).unwrap();
        assert!(
            linked.contains(url) && !linked.contains("data:font/"),
            "{text}"
        );
        assert_eq!(
            without_stylesheet(&named),
            without_stylesheet(&linked),
            "{text}"
        );
    }
}

#[test]
fn the_inferred_primary_preserves_punctuation_and_whitespace_in_aliases() {
    for alias in [
        "A, B",
        r#"A"B"#,
        "A'B",
        r"A\B",
        " A ",
        "Arrows\";}@import url(//invalid);</style><script>\\\n",
    ] {
        let config = Value::empty_object();
        let builder = Renderer::builder(&config)
            .with_all()
            .font(alias, SANS.to_vec())
            .unwrap();
        let renderer = builder.build();
        let text = "flowchart LR\n A[Hello]";
        let embedded = renderer.render(text).unwrap();
        assert!(embedded.contains("data:font/"), "{alias:?}");
        let named = renderer
            .render_with(
                text,
                &RenderOptions {
                    no_embed_fonts: true,
                    ..RenderOptions::default()
                },
            )
            .unwrap();
        assert!(
            !named.contains("data:font/") && !named.contains("<script>"),
            "{alias:?}"
        );
        roxmltree::Document::parse(&named).unwrap();
    }
}

#[test]
fn name_only_quotes_registered_fallbacks_and_preserves_metrics_only_primary() {
    let alias = "Arrows\";}@import url(//invalid);</style><script>\\\n";
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font("Host Sans", SANS.to_vec())
        .unwrap()
        .font(alias, ARROWS.to_vec())
        .unwrap()
        .font_fallbacks([alias])
        .build();
    let options = RenderOptions {
        no_embed_fonts: true,
        ..RenderOptions::default()
    };
    let svg = renderer
        .render_with("flowchart LR\n A[\"↨\"]", &options)
        .unwrap();
    roxmltree::Document::parse(&svg).unwrap();
    assert!(svg.contains(r#""Host Sans", "Arrows\22 \3b \7d \40 import"#));
    assert!(svg.contains(r#"\5c \a ""#));
    assert!(!svg.contains("@import") && !svg.contains("url(//") && !svg.contains("<script>"));
}

#[test]
fn name_only_and_embedded_renders_are_isolated_on_the_same_renderer() {
    let renderer = renderer(CFF);
    let text = "flowchart LR\n A[Hello]";
    let options = RenderOptions {
        no_embed_fonts: true,
        ..RenderOptions::default()
    };
    let named = renderer.render_with(text, &options).unwrap();
    let embedded = renderer.render(text).unwrap();
    assert!(named.contains("\"Fixture\"") && !named.contains("@font-face"));
    assert!(embedded.contains("@font-face"));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..4 {
                assert_eq!(renderer.render_with(text, &options).unwrap(), named);
            }
        });
        scope.spawn(|| {
            for _ in 0..4 {
                assert_eq!(renderer.render(text).unwrap(), embedded);
            }
        });
    });
}

#[test]
fn name_only_default_text_uses_the_measured_families() {
    let options = RenderOptions {
        no_embed_fonts: true,
        ..RenderOptions::default()
    };
    let renderer = Renderer::new(&Value::empty_object());
    let svg = renderer
        .render_with("flowchart LR\n A[\"A ↨ B\"]", &options)
        .unwrap();
    assert!(svg.contains("\"Ferrigura Sans\", \"Noto Sans Math\""));
    assert!(!svg.contains("@font-face"));
}

fn font_source(family: &str, url: &str) -> FontSource {
    FontSource {
        family: family.into(),
        weight: 400,
        style: FontStyle::Normal,
        url: url.into(),
    }
}

#[test]
fn font_sources_match_used_designs_and_keep_geometry() {
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font_face(
            "My Sans",
            STATIC_SANS.to_vec(),
            FontWeight::Number(500),
            FontStyle::Italic,
        )
        .unwrap()
        .font("Symbols", ARROWS.to_vec())
        .unwrap()
        .font_fallbacks(["Symbols"])
        .build();
    let text = "flowchart LR\n A[\"A ↨ B\"]";
    let embedded_options = RenderOptions {
        id: Some("example".to_owned()),
        ..RenderOptions::default()
    };
    let options = RenderOptions {
        no_embed_fonts: true,
        font_sources: vec![
            font_source("Unused", "https://example.invalid/unused.woff2"),
            font_source("My Sans", "https://example.invalid/wrong-design.woff2"),
            FontSource {
                style: FontStyle::Italic,
                weight: 500,
                ..font_source(
                    "my sans",
                    "https://example.invalid/font%20face.woff2?a=1&b=2",
                )
            },
            font_source("Symbols", "https://example.invalid/symbols.woff2"),
        ],
        ..embedded_options.clone()
    };
    let svg = renderer.render_with(text, &options).unwrap();
    let embedded = renderer.render_with(text, &embedded_options).unwrap();
    assert_eq!(without_stylesheet(&embedded), without_stylesheet(&svg));
    roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(svg.matches("@font-face{").count(), 2);
    assert!(svg.contains(r#"@font-face{font-family:"My Sans";font-weight:500;font-style:italic;src:url("https://example.invalid/font%20face.woff2?a=1\26 b=2")}"#));
    assert!(svg.contains(r#"src:url("https://example.invalid/symbols.woff2")"#));
    assert!(
        !svg.contains("data:font/")
            && !svg.contains("unused.woff2")
            && !svg.contains("wrong-design.woff2")
    );
    assert!(!embedded.contains("example.invalid"));
}

#[test]
fn font_sources_also_bind_default_faces_and_respect_style() {
    let renderer = Renderer::new(&Value::empty_object());
    let options = RenderOptions {
        no_embed_fonts: true,
        font_sources: vec![
            FontSource {
                weight: 700,
                ..font_source("Ferrigura Sans", "https://example.invalid/bold.woff2")
            },
            font_source("Ferrigura Sans", "https://example.invalid/normal.woff2"),
            FontSource {
                style: FontStyle::Italic,
                ..font_source("Ferrigura Sans", "https://example.invalid/italic.woff2")
            },
        ],
        ..RenderOptions::default()
    };
    let svg = renderer
        .render_with("flowchart LR\n A[\"`**plain**`\"]", &options)
        .unwrap();
    assert_eq!(svg.matches("@font-face{").count(), 1);
    assert!(svg.contains("bold.woff2") && !svg.contains("italic.woff2"));
    // A node label is regular by default.
    let regular = renderer
        .render_with("flowchart LR\n A[\"plain\"]", &options)
        .unwrap();
    assert_eq!(regular.matches("@font-face{").count(), 1);
    assert!(regular.contains("normal.woff2") && !regular.contains("italic.woff2"));
}

#[test]
fn invalid_font_sources_fail_before_rendering_without_echoing_urls() {
    let renderer = renderer(SANS);
    let valid = font_source("Fixture", "https://example.invalid/test.woff2");
    let fails = |sources, no_embed_fonts| {
        let options = RenderOptions {
            no_embed_fonts,
            font_sources: sources,
            ..RenderOptions::default()
        };
        let error = renderer
            .render_with("pie\n \"A\": 1", &options)
            .unwrap_err();
        assert!(matches!(error, ferrigura::Error::Options(_)));
        assert!(!error.to_string().contains("secret"));
    };
    fails(vec![valid.clone()], false);
    fails(
        vec![
            valid.clone(),
            FontSource {
                family: "fixture".into(),
                ..valid.clone()
            },
        ],
        true,
    );
    for weight in [0, 1001] {
        fails(
            vec![FontSource {
                weight,
                ..valid.clone()
            }],
            true,
        );
    }
    for family in ["  ", "bad\nname"] {
        fails(
            vec![FontSource {
                family: family.into(),
                ..valid.clone()
            }],
            true,
        );
    }
    for url in [
        "",
        "//example.invalid/a",
        "http://example.invalid/a",
        "file:///a",
        "data:font/woff2,secret",
        "javascript:alert(1)",
        "https://",
        "https:///empty",
        "https://a:100000/face",
        "https://user:secret@example.invalid/a",
        "https://@example.invalid/a",
        "https://a.invalid/back\\slash",
        "https://a.invalid/line\nbreak",
        "https://a.invalid/a b",
        "https://a.invalid/invalid%2",
        "https://a.invalid/invalid%ZZ",
        "https://a.invalid/\");}@import",
        "https://a.invalid/</style>",
    ] {
        fails(vec![font_source("Unused", url)], true);
    }
}

#[test]
fn font_file_and_font_file_face_load_from_disk_and_report_missing_files() {
    let font_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/ferrigura-text/tests/fixtures/defaults/fonts/FerriguraSans-Variable.ttf");
    let name_only = RenderOptions {
        no_embed_fonts: true,
        ..RenderOptions::default()
    };
    let regular = Renderer::builder(&Value::empty_object())
        .with(ferrigura::diagrams::pie())
        .font_file("Disk Sans", &font_path)
        .expect("font_file loads fixture")
        .build();
    let svg = regular
        .render_with("pie\n  \"A\" : 1\n", &name_only)
        .unwrap();
    assert!(svg.contains("Disk Sans"));

    let bold = Renderer::builder(&Value::empty_object())
        .with(ferrigura::diagrams::pie())
        .font_file_face(
            "Disk Bold",
            &font_path,
            ferrigura::FontWeight::Bold,
            FontStyle::Normal,
        )
        .expect("font_file_face loads fixture")
        .build();
    assert!(
        bold.render_with("pie\n  \"A\" : 1\n", &name_only)
            .unwrap()
            .contains("Disk Bold")
    );

    let missing = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/ferrigura-text/tests/fixtures/defaults/fonts/does-not-exist.ttf");
    assert!(matches!(
        Renderer::builder(&Value::empty_object()).font_file("Missing", &missing),
        Err(ferrigura::Error::Text(_))
    ));
    assert!(matches!(
        Renderer::builder(&Value::empty_object()).font("Broken", vec![1, 2, 3]),
        Err(ferrigura::Error::Text(_))
    ));
}

#[test]
fn builder_replaces_non_object_theme_variables_and_preserves_explicit_theme_font_family() {
    let name_only = RenderOptions {
        no_embed_fonts: true,
        ..RenderOptions::default()
    };
    let non_object = Value::from(serde_json::json!({ "themeVariables": 42 }));
    let replaced = Renderer::builder(&non_object)
        .with(ferrigura::diagrams::pie())
        .font("Fixture", SANS.to_vec())
        .unwrap()
        .build();
    assert!(
        replaced
            .render_with("pie\n  \"A\" : 1\n", &name_only)
            .unwrap()
            .contains("Fixture")
    );

    let null_root = Renderer::builder(&Value::Null)
        .with(ferrigura::diagrams::pie())
        .font("Fixture", SANS.to_vec())
        .unwrap()
        .build();
    assert!(
        null_root
            .render_with("pie\n  \"A\" : 1\n", &name_only)
            .unwrap()
            .contains("Fixture")
    );

    let explicit = Value::from(serde_json::json!({
        "themeVariables": { "fontFamily": "Explicit" }
    }));
    let preserved = Renderer::builder(&explicit)
        .with(ferrigura::diagrams::pie())
        .font("Explicit", SANS.to_vec())
        .unwrap()
        .build();
    assert!(
        preserved
            .render_with("pie\n  \"A\" : 1\n", &name_only)
            .unwrap()
            .contains("Explicit")
    );
}

#[test]
fn oversized_supplied_font_bypasses_shorthand_cache() {
    // Capacity above SHORTHAND_FONT_BYTE_BUDGET (16 MiB) must build a usable renderer without
    // retaining it in the process-wide shorthand cache.
    let mut big_a = Vec::with_capacity(17 * 1024 * 1024);
    big_a.extend_from_slice(SANS);
    let mut big_b = Vec::with_capacity(17 * 1024 * 1024);
    big_b.extend_from_slice(SANS);

    let first = Renderer::builder(&Value::empty_object())
        .with(ferrigura::diagrams::pie())
        .font("Oversized", big_a)
        .unwrap()
        .shared();
    let second = Renderer::builder(&Value::empty_object())
        .with(ferrigura::diagrams::pie())
        .font("Oversized", big_b)
        .unwrap()
        .shared();
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert!(first.render("pie\n  \"A\" : 1\n").is_ok());

    // Three distinct 6 MiB-capacity font renderers exceed the 16 MiB cache budget even though the
    // entry count stays under SHORTHAND_CAPACITY (8), evicting the oldest cached renderer.
    let shared_with_budget = |label: &str| {
        let mut bytes = Vec::with_capacity(6 * 1024 * 1024);
        bytes.extend_from_slice(SANS);
        Renderer::builder(&Value::empty_object())
            .with(ferrigura::diagrams::pie())
            .font(label, bytes)
            .unwrap()
            .shared()
    };
    let r1 = shared_with_budget("BudgetA");
    let r2 = shared_with_budget("BudgetB");
    let r3 = shared_with_budget("BudgetC");
    assert!(!std::sync::Arc::ptr_eq(&r1, &r2));
    assert!(!std::sync::Arc::ptr_eq(&r2, &r3));
    assert!(r3.render("pie\n  \"A\" : 1\n").is_ok());
}

#[test]
fn supplied_font_handles_null_theme_font_family_and_deep_config_nesting() {
    // 130-level nesting inside the active diagram section triggers the depth guard in
    // `inherit_font_roles` cleanly.
    let mut deep = Value::String("leaf".to_owned());
    for _ in 0..130 {
        let mut map = std::collections::BTreeMap::new();
        map.insert("n".to_owned(), deep);
        deep = Value::Object(map);
    }
    let mut root = std::collections::BTreeMap::new();
    root.insert("sequence".to_owned(), deep);
    let renderer = Renderer::builder(&Value::Object(root))
        .with(ferrigura::diagrams::sequence())
        .font("Fixture", SANS.to_vec())
        .unwrap()
        .build();

    let name_only = RenderOptions {
        no_embed_fonts: true,
        ..RenderOptions::default()
    };

    // Non-string `themeVariables.fontFamily` falls back to top-level `fontFamily`.
    let fallback_svg = renderer
        .render_with(
            "%%{init: {\"themeVariables\": {\"fontFamily\": 123}}}%%\nsequenceDiagram\n  A->>B: hi\n",
            &name_only,
        )
        .unwrap();
    assert!(fallback_svg.contains("Fixture"));

    // When both `themeVariables.fontFamily` and top-level `fontFamily` are non-strings,
    // inheritance is skipped so the default schema role family is not rewritten to `"Fixture"`.
    let no_primary = renderer.render_with(
        "%%{init: {\"fontFamily\": 456, \"themeVariables\": {\"fontFamily\": 123}}}%%\nsequenceDiagram\n  A->>B: hi\n",
        &name_only,
    );
    assert!(matches!(no_primary, Err(ferrigura::Error::Text(_))));
}
