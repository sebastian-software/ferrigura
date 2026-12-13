use ferrigura::{RenderOptions, Renderer, Value};

#[test]
fn html_block_breaks_survive_wrapping() {
    let renderer = Renderer::builder(&Value::empty_object()).with_all().build();
    for compat in [false, true] {
        let options = RenderOptions {
            compat,
            ..Default::default()
        };
        let svg = renderer
            .render_with(
                "flowchart TB\n A@{ label: \"<p>Compare the<br>results</p>\" }\n",
                &options,
            )
            .unwrap();
        assert!(svg.contains("Compare") && svg.contains("results"));
    }
}

#[test]
fn font_error_points_to_the_label() {
    let renderer = Renderer::builder(&Value::empty_object())
        .with_all()
        .font(
            "Fixture",
            include_bytes!(
                "../../ferrigura-text/tests/fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf"
            )
            .to_vec(),
        )
        .unwrap()
        .build();
    let source = "flowchart TB\n A[\"Build step\"]\n style A font-family:Unregistered";
    for separator in ["\n", "\r", "\r\n"] {
        let input = source.replace('\n', separator);
        let Err(error) = renderer.render_with(&input, &RenderOptions::default()) else {
            panic!("expected missing family")
        };
        assert!(
            error.to_string().contains("possible label at 2:5"),
            "{error}"
        );
    }

    let escaped = "flowchart TB\n %% Build step\n A@{ label: \"Build\\u0020step\" }\n style A font-family:Unregistered";
    let Err(ferrigura::Error::Text(ferrigura_text::TextError::Label { position, .. })) =
        renderer.render_with(escaped, &RenderOptions::default())
    else {
        panic!("expected label error")
    };
    assert_eq!(position, None);
}
