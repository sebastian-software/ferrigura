//! The font of the caller: a diagram whose family is registered measures with that face, and its
//! texts name the family through the variable that the style sheet binds to the embedded subset.

use std::sync::Arc;

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::unified::Section;
use ferrigura_render::{class, er, flowchart, sequence, state};
use ferrigura_text::{FontFamily, FontRegistry, FontStyle, FontWeight, face};

/// The family the caller registers and configures.
const FAMILY: &str = "House Sans";

/// The inputs of a render in the registered family.
struct Setup {
    fonts: Arc<FontRegistry>,
    config: MermaidConfig,
    globals: Globals,
    tokens: ThemeTokens,
}

impl Setup {
    fn new() -> Self {
        let mut fonts = FontRegistry::new();
        for weight in [FontWeight::Normal, FontWeight::Bold] {
            let data = face(FontFamily::Sans, weight, FontStyle::Normal).data();
            fonts
                .register(FAMILY, data.to_vec(), weight, FontStyle::Normal)
                .expect("the face registers");
        }
        let mut value = defaults();
        value
            .as_object_mut()
            .expect("the configuration is an object")
            .insert("fontFamily".to_owned(), Value::from(FAMILY));
        let config = typed(&value).expect("a valid configuration");
        let variables = Value::from(serde_json::json!({ "fontFamily": FAMILY }));
        Self {
            fonts: Arc::new(fonts),
            globals: Globals::of(&config),
            config,
            tokens: ThemeTokens::from_value(&Theme::ReduxColor.variables(Some(&variables))),
        }
    }

    fn context<'a, D, S>(&'a self, diagram: &'a D, section: &'a S) -> Context<'a, D, S> {
        Context {
            fonts: Some(&self.fonts),
            diagram,
            section,
            globals: &self.globals,
            theme: ThemeView {
                light: &self.tokens,
                dark: None,
            },
            id: "f",
        }
    }

    /// The variable that stands for the family at the given weight.
    fn variable(&self, weight: FontWeight) -> String {
        let face = self
            .fonts
            .resolve(FAMILY, weight, FontStyle::Normal)
            .expect("the family is registered");
        face.css_variable().expect("a registered face").to_owned()
    }
}

/// The opening tag of the `<text>` element that `text` is drawn in.
fn text_tag<'a>(svg: &'a str, text: &str) -> &'a str {
    let at = svg
        .find(&format!(">{text}<"))
        .unwrap_or_else(|| panic!("{text} is not drawn"));
    let start = svg[..at].rfind("<text").expect("a text element");
    let end = svg[start..].find('>').expect("the end of the tag") + start;
    &svg[start..end]
}

/// Checks that every one of `texts` is drawn in the family at the given weight, and that the style
/// sheet binds the variable the texts name.
fn assert_family(setup: &Setup, svg: &str, weight: FontWeight, texts: &[&str]) {
    let variable = setup.variable(weight);
    let style = &svg[svg.find("<style>").expect("a style")..svg.find("</style>").expect("its end")];
    assert!(
        style.contains(&format!("{variable}:")),
        "{variable} is not bound to a family"
    );
    for text in texts {
        let tag: String = text_tag(svg, text).split(' ').collect();
        assert!(
            tag.contains(&format!("font-family:var({variable})")),
            "{text}: {tag}"
        );
    }
}

#[test]
fn every_text_of_a_sequence_diagram_names_the_registered_family() {
    let setup = Setup::new();
    let diagram = ferrigura_syntax::sequence::parse(
        "sequenceDiagram\nparticipant Shop\nlink Shop: Home @ https://menu.test/\n\
         Shop->>Bank: charge\nNote over Bank: remember",
    )
    .expect("the diagram parses");
    let svg = sequence::render(&setup.context(&diagram, &setup.config.sequence)).expect("renders");
    let texts = ["Shop", "Bank", "Home", "charge", "remember"];
    assert_family(&setup, &svg, FontWeight::Normal, &texts);
}

#[test]
fn the_title_and_the_labels_of_a_unified_diagram_name_the_registered_family() {
    let setup = Setup::new();
    let section = Section::of(&setup.config);
    let title = "---\ntitle: Storefront\n---\n";

    let source = format!("{title}flowchart TD\nShop --> Bank");
    let diagram = ferrigura_syntax::flowchart::parse(&source).expect("the diagram parses");
    let svg = flowchart::render(&setup.context(&diagram, &section)).expect("renders");
    let texts = ["Storefront", "Shop", "Bank"];
    assert_family(&setup, &svg, FontWeight::Normal, &texts);

    let source = format!("{title}classDiagram\nShop --> Bank");
    let diagram = ferrigura_syntax::class::parse(&source).expect("the diagram parses");
    let svg = class::render(&setup.context(&diagram, &section)).expect("renders");
    assert_family(&setup, &svg, FontWeight::Normal, &["Storefront"]);
    assert_family(&setup, &svg, FontWeight::Bold, &["Shop", "Bank"]);

    let source = format!("{title}erDiagram\nShop ||--o{{ Bank : pays");
    let diagram = ferrigura_syntax::er::parse(&source).expect("the diagram parses");
    let svg = er::render(&setup.context(&diagram, &section)).expect("renders");
    assert_family(&setup, &svg, FontWeight::Normal, &["Storefront", "pays"]);
    assert_family(&setup, &svg, FontWeight::Number(600), &["Shop", "Bank"]);

    let source = format!("{title}stateDiagram-v2\nShop --> Bank");
    let diagram = ferrigura_syntax::state::parse(&source).expect("the diagram parses");
    let svg = state::render(&setup.context(&diagram, &section)).expect("renders");
    let texts = ["Storefront", "Shop", "Bank"];
    assert_family(&setup, &svg, FontWeight::Normal, &texts);
}

#[test]
fn a_family_that_is_not_registered_is_reported() {
    let mut setup = Setup::new();
    setup.globals.font_family = "Unknown Sans".to_owned();
    let diagram =
        ferrigura_syntax::sequence::parse("sequenceDiagram\nA->>B: x").expect("the diagram parses");
    let error = sequence::render(&setup.context(&diagram, &setup.config.sequence))
        .expect_err("the family has no face");
    assert!(error.to_string().contains("Unknown Sans"), "{error}");
}

#[test]
fn pie_title_uses_the_registered_primary_instead_of_the_default_semibold() {
    let setup = Setup::new();
    let diagram =
        ferrigura_syntax::pie::parse("pie title Orders\n\"Open\" : 2\n\"Closed\" : 3").unwrap();
    let svg = ferrigura_render::pie::render(&setup.context(&diagram, &setup.config.pie)).unwrap();
    assert!(text_tag(&svg, "Orders").contains(r#"font-weight="400""#));
    assert!(svg.contains(&format!("var({})", setup.variable(FontWeight::Normal))));
    assert!(!svg.contains("font-weight:600"));
}

#[test]
fn strong_words_inherit_explicit_weights_except_for_semibold_headers() {
    use ferrigura_model::flowchart::LabelType;
    use ferrigura_render::unified::label::{Anchor, LabelSpec, layout_inheriting};

    let spec = LabelSpec {
        fonts: ferrigura_render::fonts::FontContext::bundled(),
        text: "Total **cost**",
        label_type: LabelType::Markdown,
        width: 200.0,
        is_node: true,
        anchor: Anchor::Middle,
        wrap_in_style: true,
        add_background: false,
        styles: &[],
        font_size: 16.0,
        title: false,
    };
    for (weight, strong) in [(300, 300), (500, 500), (600, 700)] {
        let layout = layout_inheriting(&spec, Some(FontWeight::Number(weight))).unwrap();
        let runs = &layout.lines[0].runs;
        assert_eq!(runs.first().unwrap().weight.css_value(), weight);
        assert_eq!(runs.last().unwrap().weight.css_value(), strong);
    }
}
