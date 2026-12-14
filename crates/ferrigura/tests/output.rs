//! The SVG a pie is written as in `compat`: colors as custom properties with presentation attribute
//! fallback (decision 0011), the scope of the styles to the diagram's id, the color schemes, and
//! the accessible title and description.

use std::collections::HashSet;

use ferrigura::{
    Animation, AnimationOrder, ColorScheme, ConfigWarningOutcome, FontSource, FontStyle,
    RenderOptions, Renderer, render, render_with,
};
use ferrigura_model::value::Value;

/// The light theme's variables that the tests check, as the shipped light theme writes them.
const LIGHT_TITLE: &str = "#28253D";
const LIGHT_FIRST_SLICE: &str = "#f4a8ff";
/// The dark theme's title color.
const DARK_TITLE: &str = "#ccc";

const PIE: &str = "pie title Sports in Sweden\n  \"Bandy\" : 40\n  \"Ice-Hockey\" : 80\n";

#[test]
fn a_host_can_read_boolean_configuration_warnings() {
    const SEQUENCE: &str = "sequenceDiagram\nA->>B: x";
    let site = Value::from(serde_json::json!({"sequence": {"showSequenceNumbers": 1}}));
    let renderer = Renderer::new(&site);
    let front_matter =
        format!("---\nconfig: {{ sequence: {{ showSequenceNumbers: yes }} }}\n---\n{SEQUENCE}");
    let directive = format!(
        r#"%%{{init: {{"sequence": {{"showSequenceNumbers": "true"}}}}}}%%
{SEQUENCE}"#
    );
    for (text, found) in [
        (SEQUENCE, Value::Number(1.0)),
        (front_matter.as_str(), Value::from("yes")),
        (directive.as_str(), Value::from("true")),
    ] {
        let warnings = renderer.config_warnings(text).unwrap();
        let [warning] = warnings.as_slice() else {
            panic!("expected one configuration warning, got {warnings:?}");
        };
        assert_eq!(warning.path, "sequence.showSequenceNumbers");
        assert_eq!(warning.expected, "boolean");
        assert_eq!(warning.found, found);
        assert_eq!(
            warning.outcome,
            ConfigWarningOutcome::Replaced(Some(Value::Bool(false)))
        );
    }
    let corrected =
        format!("---\nconfig: {{ sequence: {{ showSequenceNumbers: true }} }}\n---\n{SEQUENCE}");
    assert!(renderer.config_warnings(&corrected).unwrap().is_empty());
    assert!(renderer.config_warnings(PIE).unwrap().is_empty());
}

/// The text drawn in `compat`, whose colors are the shipped themes'.
fn svg_with(text: &str, scheme: Option<ColorScheme>, id: Option<&str>) -> String {
    let options = RenderOptions {
        compat: true,
        no_embed_fonts: false,
        font_sources: Vec::new(),
        animation: None,
        id: id.map(str::to_owned),
        color_scheme: scheme,
        now: None,
    };
    render_with(text, &Value::empty_object(), &options).expect("the pie renders")
}

/// The contents of the `<style>` element.
fn style_of(svg: &str) -> &str {
    let start = svg.find("<style>").expect("a style element") + "<style>".len();
    let end = svg[start..].find("</style>").expect("the style closes") + start;
    &svg[start..end]
}

/// The diagram's id, as the root element names it.
fn id_of(svg: &str) -> String {
    let rest = svg.split_once("id=\"").expect("an id").1;
    rest.split_once('"').expect("the id closes").0.to_owned()
}

/// Every selector of the style (the text before each `{`), with the font faces left out.
fn selectors(css: &str) -> Vec<String> {
    let mut without_faces = String::new();
    let mut rest = css;
    while let Some(start) = rest.find("@font-face{") {
        without_faces.push_str(&rest[..start]);
        let end = rest[start..].find('}').expect("the face closes") + start + 1;
        rest = &rest[end..];
    }
    without_faces.push_str(rest);

    let mut found = Vec::new();
    let mut current = String::new();
    for c in without_faces.chars() {
        match c {
            '{' => {
                let selector = current.trim().to_owned();
                if !selector.is_empty() {
                    found.push(selector);
                }
                current.clear();
            }
            '}' | ';' => current.clear(),
            other => current.push(other),
        }
    }
    found
}

#[test]
fn colors_are_custom_properties_declared_on_the_diagram() {
    let out = svg_with(PIE, None, Some("pie-one"));
    let css = style_of(&out);
    assert!(css.starts_with("@font-face"), "the faces come first");
    assert!(
        css.contains("#pie-one{"),
        "the declarations are on the diagram"
    );
    assert!(
        css.contains(&format!("--pie1: {LIGHT_FIRST_SLICE};")),
        "the first slice colour is a custom property"
    );
    assert!(
        css.contains(&format!("--pieTitleTextColor: {LIGHT_TITLE};")),
        "the title colour is a custom property"
    );
}

#[test]
fn colors_in_rules_are_references_to_the_custom_properties() {
    let out = svg_with(PIE, None, Some("pie-one"));
    let css = style_of(&out);
    assert!(
        css.contains("#pie-one .pieCircle.pie-slot-0{fill: var(--pie1);}"),
        "{css}"
    );
    assert!(css.contains("fill: var(--pieTitleTextColor)"), "{css}");
    assert!(css.contains("stroke: var(--pieOuterStrokeColor)"), "{css}");
}

#[test]
fn elements_keep_their_color_as_a_presentation_attribute() {
    let out = svg_with(PIE, None, Some("pie-one"));
    assert!(
        out.contains("class=\"pieCircle pie-slot-0\" d=\"")
            && out.contains(&format!("fill=\"{LIGHT_FIRST_SLICE}\"")),
        "{out}"
    );
    assert!(
        out.contains(&format!("class=\"pieTitleText\" fill=\"{LIGHT_TITLE}\"")),
        "{out}"
    );
}

#[test]
fn no_element_sets_a_color_inline() {
    let out = svg_with(PIE, None, Some("pie-one"));
    let body = out
        .split("</style>")
        .nth(1)
        .expect("a body after the style");
    assert!(!body.contains("style=\"fill"), "{body}");
    assert!(!body.contains("style=\"stroke"), "{body}");
    // The only inline style left is the width of the root element.
    assert_eq!(out.matches(" style=\"").count(), 1, "{out}");
}

#[test]
fn the_light_scheme_writes_the_light_theme_only() {
    let out = svg_with(PIE, Some(ColorScheme::Light), Some("pie-one"));
    assert!(!out.contains("@media"), "{out}");
    assert!(out.contains(&format!("fill=\"{LIGHT_TITLE}\"")), "{out}");
}

#[test]
fn the_dark_scheme_draws_with_the_dark_theme() {
    let out = svg_with(PIE, Some(ColorScheme::Dark), Some("pie-one"));
    assert!(!out.contains("@media"), "{out}");
    assert!(
        out.contains(&format!("--pieTitleTextColor: {DARK_TITLE};")),
        "{out}"
    );
    assert!(out.contains(&format!("fill=\"{DARK_TITLE}\"")), "{out}");
}

#[test]
fn auto_writes_the_colors_that_differ_as_light_dark_values() {
    let out = svg_with(PIE, Some(ColorScheme::Auto), Some("pie-one"));
    let css = style_of(&out);
    assert!(!css.contains("@media"), "{css}");
    assert!(
        css.contains("svg:root{color-scheme:light dark;}#pie-one{"),
        "a standalone SVG follows the viewer's scheme: {css}"
    );
    assert!(
        css.contains(&format!(
            "--pieTitleTextColor:light-dark({LIGHT_TITLE},{DARK_TITLE});"
        )),
        "{css}"
    );
    // The attributes carry the light colors, which viewers without custom properties draw.
    assert!(out.contains(&format!("fill=\"{LIGHT_TITLE}\"")), "{out}");
}

#[test]
fn every_selector_starts_with_the_diagram_id() {
    for scheme in [None, Some(ColorScheme::Light), Some(ColorScheme::Auto)] {
        let out = svg_with(PIE, scheme, Some("pie-one"));
        for selector in selectors(style_of(&out)) {
            assert!(
                // `svg:root` matches only a standalone SVG, never one inside a page.
                selector.starts_with("#pie-one")
                    || selector.starts_with("@media")
                    || selector == "svg:root",
                "{selector} is not scoped, in {scheme:?}"
            );
        }
    }
}

#[test]
fn the_mermaid_font_family_is_scoped_to_the_svg() {
    let diagrams = [
        "erDiagram\n  BOOK",
        "mindmap\n  root",
        "quadrantChart\n  A: [0.2, 0.3]",
        "sequenceDiagram\n  A->>B: Hello",
        "xychart\n  bar [1, 2]",
    ];
    for compat in [false, true] {
        let options = RenderOptions {
            id: Some("example".to_owned()),
            compat,
            ..RenderOptions::default()
        };
        for diagram in diagrams {
            let svg = render_with(diagram, &Value::empty_object(), &options).unwrap();
            let css = style_of(&svg);
            assert!(css.contains("#example{--mermaid-font-family:"), "{diagram}");
            assert!(!css.contains(":root{--mermaid-font-family:"), "{diagram}");
        }
    }
}

#[test]
fn two_diagrams_with_different_ids_share_no_selector() {
    let first = svg_with(PIE, None, Some("pie-one"));
    let second = svg_with("pie\n  \"x\" : 1\n", None, Some("pie-two"));
    for selector in selectors(style_of(&first)) {
        assert!(!selector.starts_with("#pie-two"), "{selector}");
    }
    for selector in selectors(style_of(&second)) {
        assert!(!selector.starts_with("#pie-one"), "{selector}");
    }
}

#[test]
fn the_default_id_comes_from_the_text_and_the_configuration() {
    let first = render(PIE, &Value::empty_object()).expect("renders");
    let again = render(PIE, &Value::empty_object()).expect("renders");
    let other = render("pie\n  \"x\" : 1\n", &Value::empty_object()).expect("renders");
    let other_config = Value::from(serde_json::json!({ "theme": "redux-dark-color" }));
    let themed = render(PIE, &other_config).expect("renders");
    assert_eq!(id_of(&first), id_of(&again));
    assert_ne!(id_of(&first), id_of(&other));
    assert_ne!(id_of(&first), id_of(&themed));
    let flow = render("flowchart LR\n A --> B\n", &Value::empty_object()).expect("renders");
    assert_eq!(id_of(&flow), "ferrigura-b47b686cae9bdd65");
}

#[test]
fn derived_ids_scope_the_same_text_rendered_in_different_schemes() {
    let light = svg_with(PIE, Some(ColorScheme::Light), None);
    let dark = svg_with(PIE, Some(ColorScheme::Dark), None);
    let light_id = id_of(&light);
    let dark_id = id_of(&dark);
    assert_ne!(light_id, dark_id);
    for (svg, own, other) in [(&light, &light_id, &dark_id), (&dark, &dark_id, &light_id)] {
        let css = style_of(svg);
        assert!(css.contains(&format!("#{own}{{")));
        assert!(!css.contains(&format!("#{other}")));
    }
}

#[test]
fn derived_ids_distinguish_look_animation_and_font_output() {
    let renderer = Renderer::new(&Value::empty_object());
    let animation = Animation::default();
    let mut flow_animation = animation;
    flow_animation.order = AnimationOrder::Flow;
    let source = FontSource {
        family: "Lexica Ultralegible".into(),
        weight: 400,
        style: FontStyle::Normal,
        url: "https://example.invalid/first.woff2".into(),
    };
    let mut ids = HashSet::new();
    for options in [
        RenderOptions::default(),
        RenderOptions {
            compat: true,
            ..RenderOptions::default()
        },
        RenderOptions {
            animation: Some(animation),
            ..RenderOptions::default()
        },
        RenderOptions {
            animation: Some(Animation::new(2.0).unwrap()),
            ..RenderOptions::default()
        },
        RenderOptions {
            animation: Some(flow_animation),
            ..RenderOptions::default()
        },
        RenderOptions {
            no_embed_fonts: true,
            ..RenderOptions::default()
        },
        RenderOptions {
            no_embed_fonts: true,
            font_sources: vec![source.clone()],
            ..RenderOptions::default()
        },
        RenderOptions {
            no_embed_fonts: true,
            font_sources: vec![FontSource {
                url: "https://example.invalid/second.woff2".into(),
                ..source
            }],
            ..RenderOptions::default()
        },
    ] {
        let svg = renderer.render_with(PIE, &options).unwrap();
        assert!(ids.insert(id_of(&svg)), "{options:?}");
    }
}

#[test]
fn derived_ids_distinguish_fixed_gantt_times() {
    let renderer = Renderer::new(&Value::empty_object());
    let text = "gantt\n dateFormat YYYY-MM-DD\n Build :2026-01-01, 4d\n";
    let at = |now| {
        renderer
            .render_with(
                text,
                &RenderOptions {
                    now: Some(now),
                    ..RenderOptions::default()
                },
            )
            .unwrap()
    };
    let january_first = 1_767_225_600_000;
    let january_second = january_first + 86_400_000;
    let first = at(january_first);
    assert_eq!(first, at(january_first));
    assert_ne!(id_of(&first), id_of(&at(january_second)));
}

#[test]
fn an_id_that_is_not_a_css_identifier_is_refused() {
    for bad in ["1pie", "my pie", "a.b", "", "x{}"] {
        let options = RenderOptions {
            compat: false,
            no_embed_fonts: false,
            font_sources: Vec::new(),
            animation: None,
            id: Some(bad.to_owned()),
            color_scheme: None,
            now: None,
        };
        assert!(
            render_with(PIE, &Value::empty_object(), &options).is_err(),
            "{bad:?} was accepted"
        );
    }
    assert!(svg_with(PIE, None, Some("my-pie_2")).contains("id=\"my-pie_2\""));
}

#[test]
fn accessible_title_and_description_are_the_first_children() {
    let text = "pie title Sports\n  accTitle: A neat title\n  accDescr: A neat description\n  \"Bandy\" : 40\n";
    let out = svg_with(text, None, Some("pie-one"));
    let start = out.find("<svg").expect("a root");
    let after_root = &out[out[start..].find('>').expect("the root closes") + start + 1..];
    assert!(
        after_root.starts_with("<title id=\"chart-title-pie-one\">A neat title</title><desc id=\"chart-desc-pie-one\">A neat description</desc>"),
        "{out}"
    );
}

#[test]
fn the_root_refers_to_the_title_and_the_description() {
    let text = "pie\n  accTitle: A neat title\n  accDescr: A neat description\n  \"Bandy\" : 40\n";
    let out = svg_with(text, None, Some("pie-one"));
    assert!(out.contains("role=\"graphics-document document\""), "{out}");
    assert!(out.contains("aria-roledescription=\"pie\""), "{out}");
    assert!(
        out.contains("aria-labelledby=\"chart-title-pie-one\""),
        "{out}"
    );
    assert!(
        out.contains("aria-describedby=\"chart-desc-pie-one\""),
        "{out}"
    );
}

#[test]
fn without_accessible_texts_there_is_no_title_or_description() {
    let out = svg_with(PIE, None, Some("pie-one"));
    assert!(!out.contains("<title"), "{out}");
    assert!(!out.contains("<desc"), "{out}");
    assert!(!out.contains("aria-labelledby"), "{out}");
    assert!(!out.contains("aria-describedby"), "{out}");
}

#[test]
fn accessible_texts_are_escaped() {
    let text = "pie\n  accTitle: a < b & c\n  \"Bandy\" : 40\n";
    let out = svg_with(text, None, Some("pie-one"));
    assert!(out.contains("a &lt; b &amp; c</title>"), "{out}");
}

#[test]
fn sequence_text_inherits_the_embedded_font_in_standalone_svg() {
    let svg = render(
        "sequenceDiagram\n participant App\n participant API\n App->>API: Request\n Note over App,API: The token expires after an hour\n",
        &Value::from(serde_json::json!({ "fontFamily": "Unavailable Font" })),
    ).expect("renders");
    let doc = roxmltree::Document::parse(&svg).expect("valid SVG");
    let css = doc
        .descendants()
        .find(|n| n.has_tag_name("style"))
        .unwrap()
        .text()
        .unwrap();
    assert!(css.contains("@font-face{font-family:\"fg-"));
    for text in doc.descendants().filter(|n| n.has_tag_name("text")) {
        let style = text.attribute("style").unwrap_or_default();
        assert!(!style.contains("font-family:"), "{style}");
    }
    let note = doc
        .descendants()
        .find(|n| n.has_tag_name("rect") && n.attribute("class") == Some("note"))
        .unwrap();
    assert_eq!(
        note.attribute("data-look"),
        None,
        "Mermaid notes have no neo shadow"
    );
    assert_eq!(note.attribute("filter"), None);
    assert!(
        doc.descendants().any(|n| n.has_tag_name("rect")
            && n.attribute("class").is_some_and(|c| c.contains("actor"))
            && n.attribute("filter").is_some()),
        "participant shadows remain"
    );
}

#[test]
fn sequence_fonts_embed_the_decoded_entity_glyphs() {
    let config = Value::empty_object();
    let options = RenderOptions {
        id: Some("entities".to_owned()),
        ..RenderOptions::default()
    };
    let draw = |label| {
        render_with(
            &format!("sequenceDiagram\n participant A as {label}\n Note over A: {label}\n"),
            &config,
            &options,
        )
        .unwrap()
    };
    assert_eq!(
        style_of(&draw("A #lt; B #gt; C")),
        style_of(&draw("A < B > C"))
    );
}

#[test]
fn compat_switches_the_rendering_per_render_without_leaking() {
    use ferrigura::Renderer;
    let renderer = Renderer::new(&Value::empty_object());
    let drawn = RenderOptions {
        id: Some("mode".to_owned()),
        ..RenderOptions::default()
    };
    let compatible = RenderOptions {
        compat: true,
        ..drawn.clone()
    };
    let sequence = "sequenceDiagram\n actor User\n participant App\n User->>App: Open\n";
    let small = renderer.render_with(sequence, &drawn).unwrap();
    let large = renderer.render_with(sequence, &compatible).unwrap();
    let top = |svg: &str| {
        let doc = roxmltree::Document::parse(svg).unwrap();
        let rect = doc
            .descendants()
            .find(|n| {
                n.has_tag_name("rect")
                    && n.attribute("name") == Some("App")
                    && n.attribute("class") == Some("actor actor-top")
            })
            .unwrap();
        rect.attribute("height").unwrap().to_owned()
    };
    assert_eq!(top(&small), "56");
    assert_eq!(top(&large), "76");
    assert_eq!(renderer.render_with(sequence, &drawn).unwrap(), small);
    assert_eq!(renderer.render_with(sequence, &compatible).unwrap(), large);
    let flowchart = "flowchart TD\n A[Draft] --> B{Review}\n B -->|Changes| A\n B --> C[Publish]\n";
    assert_ne!(
        renderer.render_with(flowchart, &drawn).unwrap(),
        renderer.render_with(flowchart, &compatible).unwrap()
    );
    for source in [
        "pie\n \"A\" : 1\n",
        "classDiagram\n A --> B\n",
        "stateDiagram-v2\n A --> B\n",
        "erDiagram\n A ||--o{ B : uses\n",
    ] {
        assert_ne!(
            renderer.render_with(source, &drawn).unwrap(),
            renderer.render_with(source, &compatible).unwrap()
        );
    }
}

#[test]
fn edge_labels_mask_their_lines_across_diagram_types_and_render_modes() {
    let sources = [
        "flowchart LR\n A -->|readable| B\n",
        "classDiagram\n A --> B : readable\n",
        "stateDiagram-v2\n A --> B : readable\n",
        "erDiagram\n A ||--o{ B : readable\n",
    ];
    for source in sources {
        for look in ["classic", "neo"] {
            for scheme in [ColorScheme::Light, ColorScheme::Dark, ColorScheme::Auto] {
                for compat in [false, true] {
                    let svg = render_with(
                        source,
                        &Value::from(serde_json::json!({ "look": look })),
                        &RenderOptions {
                            compat,
                            color_scheme: Some(scheme),
                            ..RenderOptions::default()
                        },
                    )
                    .expect("renders");
                    let doc = roxmltree::Document::parse(&svg).expect("valid SVG");
                    let backgrounds: Vec<_> = doc
                        .descendants()
                        .filter(|node| {
                            node.has_tag_name("rect")
                                && node.attribute("class") == Some("background")
                                && node.attribute("width").is_some()
                                && node.ancestors().any(|ancestor| {
                                    ancestor.attribute("class") == Some("edgeLabel")
                                })
                        })
                        .collect();
                    assert!(!backgrounds.is_empty(), "no edge label: {source}");
                    for background in backgrounds {
                        // A shared inline default must win over the per-type half-opacity CSS.
                        // Keep fill in the theme, so explicitly transparent colors still apply.
                        let style = background.attribute("style").unwrap_or_default();
                        assert!(
                            style
                                .split(';')
                                .any(|declaration| declaration == "opacity:1"),
                            "{source}, {look}, {scheme:?}, compat={compat}: {style}"
                        );
                        assert!(!style.contains("fill:"), "{style}");
                    }
                }
            }
        }
    }
}

#[test]
fn xychart_embeds_each_font_face_once() {
    let source = "\
xychart-beta
    title \"Sales Revenue\"
    x-axis [jan, feb, mar]
    y-axis \"Revenue (in $)\" 0 --> 100
    bar [30, 60, 90]
    line [20, 50, 80]
";
    let svg = ferrigura::render(source, &Value::empty_object()).expect("renders");
    let doc = roxmltree::Document::parse(&svg).expect("valid SVG");
    let style = doc
        .descendants()
        .find(|node| node.has_tag_name("style"))
        .and_then(|node| node.text())
        .expect("style element");
    let rules: Vec<&str> = style
        .match_indices("@font-face{")
        .map(|(start, _)| {
            let rest = &style[start..];
            let end = rest.find('}').expect("closing brace") + 1;
            &rest[..end]
        })
        .collect();
    assert!(!rules.is_empty(), "expected embedded @font-face rule");
    let unique: std::collections::BTreeSet<&str> = rules.iter().copied().collect();
    assert_eq!(
        rules.len(),
        unique.len(),
        "duplicate @font-face rules in xychart <style>: {rules:?}"
    );
}
