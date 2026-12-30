//! The `Renderer`: one that resolves its configuration once gives the output of the shorthand
//! `render_with`, byte for byte, for a text without directives, one with directives and front matter,
//! and one that changes the themes; and it serves renders on several threads at once.

use std::thread;

use ferrigura::{ColorScheme, RenderOptions, Renderer, render, render_with};
use ferrigura_model::value::Value;

const PIE: &str = "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n";
const FLOWCHART: &str = "flowchart LR\n  A[Start] --> B{Choice}\n  B -->|yes| C[Done]\n";
const SEQUENCE: &str = "sequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi\n";
const DIRECTED_PIE: &str =
    "%%{init: {\"theme\": \"forest\"}}%%\npie\n  \"Dogs\" : 386\n  \"Cats\" : 85\n";
const FRONT_MATTER_PIE: &str = "---\nconfig:\n  theme: dark\n  themeVariables:\n    pie1: \"#00ff00\"\n---\npie\n  \"Dogs\" : 386\n";

const TEXTS: [&str; 5] = [PIE, FLOWCHART, SEQUENCE, DIRECTED_PIE, FRONT_MATTER_PIE];

const SCHEMES: [Option<ColorScheme>; 4] = [
    None,
    Some(ColorScheme::Light),
    Some(ColorScheme::Dark),
    Some(ColorScheme::Auto),
];

/// A configuration, as JSON.
fn value(json: &str) -> Value {
    Value::from(serde_json::from_str::<serde_json::Value>(json).expect("the JSON parses"))
}

fn configurations() -> Vec<Value> {
    vec![
        value("{}"),
        value(
            r##"{"themeVariables":{"primaryColor":"#336699","lineColor":"#ff00aa"},"fontFamily":"Arial"}"##,
        ),
        value(r#"{"theme":"redux-dark-color","look":"classic"}"#),
        value(r#"{"theme":"forest","look":"handDrawn","layout":"elk"}"#),
    ]
}

/// The output of a render, or its message, so that the results compare.
fn outcome(result: Result<String, ferrigura::Error>) -> Result<String, String> {
    result.map_err(|error| error.to_string())
}

#[test]
fn a_renderer_gives_the_output_of_the_shorthand_for_every_text_and_scheme() {
    for config in configurations() {
        // One renderer for all the texts, so that a render cannot leave anything behind for the next.
        let renderer = Renderer::new(&config);
        for text in TEXTS {
            for scheme in SCHEMES {
                let options = RenderOptions {
                    color_scheme: scheme,
                    ..RenderOptions::default()
                };
                assert_eq!(
                    outcome(renderer.render_with(text, &options)),
                    outcome(render_with(text, &config, &options)),
                    "{config:?} with {scheme:?} for {text:?}"
                );
            }
        }
    }
}

#[test]
fn the_default_render_is_the_default_shorthand() {
    let renderer = Renderer::new(&Value::empty_object());
    for text in TEXTS {
        assert_eq!(
            outcome(renderer.render(text)),
            outcome(render(text, &Value::empty_object()))
        );
    }
}

#[test]
fn a_renderer_of_a_configuration_that_is_not_an_object_gives_the_shorthand_output() {
    // Such a configuration reads as the defaults, and its id is derived from `null` as it always was.
    let renderer = Renderer::new(&Value::Null);
    assert_eq!(
        outcome(renderer.render(PIE)),
        outcome(render(PIE, &Value::Null))
    );
}

#[test]
fn a_renderer_gives_the_errors_of_the_shorthand() {
    let renderer = Renderer::new(&Value::empty_object());
    assert_eq!(
        outcome(renderer.render("not a diagram\n")),
        outcome(render("not a diagram\n", &Value::empty_object()))
    );
    let options = RenderOptions {
        id: Some("1st".to_owned()),
        ..RenderOptions::default()
    };
    assert_eq!(
        outcome(renderer.render_with(PIE, &options)),
        outcome(render_with(PIE, &Value::empty_object(), &options))
    );
    assert!(renderer.render_with(PIE, &options).is_err());
}

#[test]
fn one_renderer_serves_renders_on_several_threads() {
    let renderer = Renderer::new(&value(r#"{"theme":"forest"}"#));
    let expected: Vec<String> = TEXTS
        .iter()
        .map(|text| renderer.render(text).expect("the text renders"))
        .collect();
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for (text, svg) in TEXTS.iter().zip(&expected) {
                    assert_eq!(&renderer.render(text).expect("the text renders"), svg);
                }
            });
        }
    });
}

#[test]
fn the_shorthand_gives_the_output_of_a_fresh_renderer_after_its_cache_is_full() {
    // More configurations than the cache keeps: each one is resolved again when it comes back.
    let configs: Vec<Value> = (0..12)
        .map(|index| value(&format!(r#"{{"pie":{{"textPosition":0.{}}}}}"#, 30 + index)))
        .collect();
    for _ in 0..2 {
        for config in &configs {
            assert_eq!(
                outcome(render(PIE, config)),
                outcome(Renderer::new(config).render(PIE))
            );
        }
    }
}

#[test]
fn configurations_that_differ_only_in_the_sign_of_zero_have_their_own_ids() {
    // The derived id hashes the configuration as it serializes, so `-0` and `0` give different ids,
    // and the shorthand must not hand the renderer of one to the other.
    let negative = value(r#"{"unused":-0.0}"#);
    let positive = value(r#"{"unused":0.0}"#);
    let negative_svg = render(PIE, &negative).expect("the pie renders");
    let positive_svg = render(PIE, &positive).expect("the pie renders");
    assert_ne!(negative_svg, positive_svg);
    assert_eq!(
        negative_svg,
        Renderer::new(&negative)
            .render(PIE)
            .expect("the pie renders")
    );
    assert_eq!(
        positive_svg,
        Renderer::new(&positive)
            .render(PIE)
            .expect("the pie renders")
    );
}

#[test]
fn host_limits_apply_to_raw_text_and_edges() {
    let text = "%% 😀\npie\n\"A\": 1";
    let length = text.encode_utf16().count();
    for limit in [length, length + 1] {
        assert!(render(text, &value(&format!(r#"{{"maxTextSize":{limit}}}"#))).is_ok());
    }
    assert!(
        render(
            text,
            &value(&format!(r#"{{"maxTextSize":{}}}"#, length - 1))
        )
        .unwrap_err()
        .to_string()
        .contains("maxTextSize")
    );
    let directed = "---\nconfig:\n  maxTextSize: 9999\n---\npie\n\"A\": 1";
    assert!(
        render(directed, &value(r#"{"maxTextSize":20,"secure":[]}"#))
            .unwrap_err()
            .to_string()
            .contains("maxTextSize")
    );
    for invalid in ["-1", "1.5", "null", "\"1\""] {
        assert!(
            render(text, &value(&format!(r#"{{"maxTextSize":{invalid}}}"#)))
                .unwrap_err()
                .to_string()
                .contains("maxTextSize")
        );
        assert!(
            render(text, &value(&format!(r#"{{"maxEdges":{invalid}}}"#)))
                .unwrap_err()
                .to_string()
                .contains("maxEdges")
        );
    }
    let flow = "---\nconfig:\n  maxEdges: 99\n---\nflowchart LR\n A --> B\n B --> C\n";
    let options = RenderOptions::default();
    assert!(render_with(flow, &value(r#"{"maxEdges":2,"secure":[]}"#), &options).is_ok());
    assert!(render_with(flow, &value(r#"{"maxEdges":3}"#), &options).is_ok());
    assert!(
        render_with(flow, &value(r#"{"maxEdges":1,"secure":[]}"#), &options)
            .unwrap_err()
            .to_string()
            .contains("Edge limit")
    );
}

#[test]
fn malformed_source_and_options_keep_error_precedence() {
    let renderer = Renderer::new(&Value::empty_object());
    let options = RenderOptions {
        id: Some("invalid id".to_owned()),
        ..RenderOptions::default()
    };
    let invalid_yaml = "---\ntitle: My: diagram\n---\nflowchart LR\nA --> B\n";
    let error = renderer.render_with(invalid_yaml, &options).unwrap_err();
    let ferrigura::Error::Parse(error) = error else {
        panic!("expected a positioned parse error, got {error}");
    };
    assert_eq!((error.line, error.column), (2, 10));
    assert_eq!(
        error.message,
        "invalid front matter: bad indentation of a mapping entry"
    );
    let valid = "---\ntitle: Test\n---\npie\n\"a\": 1";
    assert!(
        renderer
            .render_with(valid, &options)
            .unwrap_err()
            .to_string()
            .contains("invalid id")
    );
}

#[test]
fn quadrant_chart_syntax_error_is_reported() {
    let renderer = Renderer::new(&Value::empty_object());
    let err = renderer
        .render("quadrantChart\n  point A: [not-a-coord]\n")
        .unwrap_err();
    assert!(matches!(err, ferrigura::Error::Parse(_)), "{err:?}");
}

#[test]
fn flowchart_probes_return_elk_stages_and_reject_invalid_inputs() {
    let stages = ferrigura::probes::flowchart_elk_stages(
        FLOWCHART,
        &Value::empty_object(),
        &RenderOptions::default(),
    )
    .expect("flowchart ELK probe succeeds");
    assert!(stages["elkInput"].is_object());
    assert!(stages["elkOutput"].is_object());

    let not_flow = ferrigura::probes::flowchart_elk_stages(
        PIE,
        &Value::empty_object(),
        &RenderOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(not_flow, ferrigura::Error::Parse(ref e) if e.message == "not a flowchart"),
        "{not_flow:?}"
    );

    let too_long = ferrigura::probes::flowchart_elk_stages(
        FLOWCHART,
        &value(r#"{"maxTextSize": 5}"#),
        &RenderOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(too_long, ferrigura::Error::Options(_)),
        "{too_long:?}"
    );

    let bad_id = ferrigura::probes::flowchart_elk_stages(
        FLOWCHART,
        &Value::empty_object(),
        &RenderOptions {
            id: Some("123bad".to_owned()),
            ..RenderOptions::default()
        },
    )
    .unwrap_err();
    assert!(matches!(bad_id, ferrigura::Error::Options(_)), "{bad_id:?}");
}

#[test]
fn config_warnings_propagates_limit_detection_plugin_and_directive_errors() {
    let limited = Renderer::new(&value(r#"{"maxTextSize": 5}"#));
    assert!(matches!(
        limited.config_warnings(PIE),
        Err(ferrigura::Error::Options(_))
    ));

    let full = Renderer::new(&Value::empty_object());
    assert!(matches!(
        full.config_warnings("not a diagram"),
        Err(ferrigura::Error::Parse(_))
    ));

    let pie_only = Renderer::builder(&Value::empty_object())
        .with(ferrigura::diagrams::pie())
        .build();
    assert!(matches!(
        pie_only.config_warnings(FLOWCHART),
        Err(ferrigura::Error::Unsupported(_))
    ));

    let bad_directive =
        "%%{init: {\"grid\": {\"placements\": {\"a\": {\"row\": 1.5}}}}}%%\npie\n  \"A\" : 1\n";
    assert!(matches!(
        full.config_warnings(bad_directive),
        Err(ferrigura::Error::Parse(_))
    ));
    assert!(matches!(
        full.render(bad_directive),
        Err(ferrigura::Error::Parse(_))
    ));
}

#[test]
fn canonical_json_fallback_and_null_directives_hash_and_cache_cleanly() {
    // Nesting beyond serde_json's 128-level recursion limit forces `canonical_value_json` during
    // Renderer::build; include booleans, a number, and a multi-element array at the leaf.
    let mut leaf = std::collections::BTreeMap::new();
    leaf.insert("nan".to_owned(), Value::Number(f64::NAN));
    leaf.insert("yes".to_owned(), Value::Bool(true));
    leaf.insert("no".to_owned(), Value::Bool(false));
    leaf.insert(
        "list".to_owned(),
        Value::Array(vec![Value::Null, Value::Number(1.0)]),
    );
    let mut nested = Value::Object(leaf);
    for _ in 0..135 {
        let mut outer = std::collections::BTreeMap::new();
        outer.insert("n".to_owned(), nested);
        nested = Value::Object(outer);
    }
    let renderer = Renderer::new(&nested);
    let directed = "%%{init: {\"theme\": null}}%%\npie\n  \"A\" : 1\n";
    let first = renderer.render(directed).expect("first render");
    let second = renderer.render(directed).expect("cached render");
    assert_eq!(first, second);
    assert!(first.starts_with("<svg "));
}

#[test]
#[ignore = "spawned by missing_default_fonts_returns_a_text_error in a clean child process"]
fn missing_default_fonts_child() {
    let err = Renderer::new(&Value::empty_object())
        .render(PIE)
        .unwrap_err();
    assert!(
        matches!(err, ferrigura::Error::Text(_)),
        "expected Text error without default fonts, got {err:?}"
    );
}

#[test]
fn missing_default_fonts_returns_a_text_error() {
    let empty_dir =
        std::env::temp_dir().join(format!("ferrigura-empty-fonts-{}", std::process::id()));
    std::fs::create_dir_all(&empty_dir).expect("create temp dir");
    let exe = std::env::current_exe().expect("current test binary");
    let output = std::process::Command::new(exe)
        .args([
            "--exact",
            "missing_default_fonts_child",
            "--ignored",
            "--nocapture",
        ])
        .env("FERRIGURA_FONT_DIR", &empty_dir)
        .env("HOME", &empty_dir)
        .env("XDG_CACHE_HOME", &empty_dir)
        .output()
        .expect("spawn child test process");
    let _ = std::fs::remove_dir_all(&empty_dir);
    assert!(
        output.status.success(),
        "child test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_key_that_the_site_secures_is_closed_to_every_reader_of_the_text() {
    let mindmap =
        "mindmap\n  root{{Some very long text to wrap}}\n    leaf((Another long line of text))\n";
    let options = RenderOptions {
        id: Some("d".to_owned()),
        ..RenderOptions::default()
    };
    let draw = |text: &str, site: &str| render_with(text, &value(site), &options).unwrap();
    for (key, settings, text) in [
        // The mindmap's parser reads its settings from the text.
        ("padding", r#"{"mindmap":{"padding":80}}"#, mindmap),
        (
            "maxNodeWidth",
            r#"{"mindmap":{"maxNodeWidth":60}}"#,
            mindmap,
        ),
        // The top-level layout replaces a mindmap's own.
        ("layout", r#"{"layout":"tidy-tree"}"#, mindmap),
        // The default rendering keeps a font size that the user sets.
        ("fontSize", r#"{"fontSize":30}"#, SEQUENCE),
        (
            "lineColor",
            r##"{"themeVariables":[{"lineColor":"#123456"}]}"##,
            FLOWCHART,
        ),
    ] {
        let directed = format!("%%{{init: {settings}}}%%\n{text}");
        let secured = format!(r#"{{"secure":["{key}"]}}"#);
        assert_eq!(draw(&directed, &secured), draw(text, "{}"), "{key}");
        assert_ne!(draw(&directed, "{}"), draw(text, "{}"), "{key}");
    }
}
