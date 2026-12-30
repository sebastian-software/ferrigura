//! Uses only documented paths from the ferrigura package.

use ferrigura::{
    Animation, AnimationOrder, ColorScheme, ConfigWarning, ConfigWarningOutcome, DiagramWarning,
    Error, LayoutEngine, ParseError, RenderOptions, Renderer, TextError, Value, diagrams,
};

const DIAGRAM: &str = "flowchart LR\n  A[Prepare] --> B[Publish]\n";

fn main() -> Result<(), Error> {
    let site = Value::Object([("theme".into(), Value::String("redux-color".into()))].into());
    let renderer = Renderer::builder(&site).with(diagrams::flowchart()).build();
    let options = RenderOptions {
        id: Some("release-flow".into()),
        color_scheme: Some(ColorScheme::Light),
        animation: Some(Animation::default()),
        ..RenderOptions::default()
    };
    assert_eq!(
        options.animation.map(|animation| animation.order),
        Some(AnimationOrder::Source)
    );
    let rendered: String = renderer.render_with_engine(DIAGRAM, &options, LayoutEngine::Elk)?;
    assert!(rendered.contains("id=\"release-flow\""));
    let warnings: Vec<ConfigWarning> = renderer.config_warnings(DIAGRAM)?;
    assert!(
        warnings
            .iter()
            .all(|warning| !matches!(warning.outcome, ConfigWarningOutcome::Dropped))
    );

    let ignored: Vec<DiagramWarning> = renderer.diagram_warnings(DIAGRAM)?;
    assert!(ignored.iter().all(|warning| !warning.message.is_empty()));

    let unsupported = renderer.render("pie\n  \"Dogs\" : 386\n").unwrap_err();
    assert_eq!(category(&unsupported), "unsupported diagram");
    Ok(())
}

fn category(error: &Error) -> &'static str {
    match error {
        Error::Parse(ParseError { .. }) => "parse",
        Error::Config(_) => "configuration",
        Error::Options(_) => "render options",
        Error::Text(TextError::Shape(message)) => {
            // Callers can read the diagnostic without depending on the shaper.
            let _: &str = message.as_str();
            "shaping"
        }
        Error::Text(_) => "text",
        Error::Layout(_) => "layout",
        Error::Unsupported(_) => "unsupported diagram",
        _ => "other",
    }
}
