//! Label runs that Mermaid 13 styles: underline, strike-through, sub- and superscripts, and code
//! spans, drawn in a flowchart.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart;
use ferrigura_render::style::{Roles, Tone};
use ferrigura_render::unified::Section;
use ferrigura_syntax::flowchart as fc_syntax;

fn render(source: &str, markdown: bool) -> String {
    let config = typed(&defaults()).expect("valid config");
    let mut globals = Globals::of(&config);
    globals.markdown_always_on = Some(markdown);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let diagram = fc_syntax::parse(source).expect("parse flowchart");
    let mut section = Section::of(&config);
    section.tone = Tone::Light;
    section.roles = Roles::Flowchart;
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        section: &section,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "runs",
    };
    flowchart::render(&ctx).expect("render flowchart")
}

#[test]
fn decorated_and_shifted_runs_carry_their_lines_and_baselines() {
    let svg = render(
        concat!(
            "flowchart LR\n",
            "  A[\"H<sub>2</sub>O and x<sup>2</sup>\"] --> B[\"a <u>under</u> <s>struck</s> ",
            "<ins>and</ins> <del>gone</del> <strike>old</strike>\"]\n",
            "  B --> C[\"<u>one</u> <u>two</u><br><i><u>slanted</u></i>\"]\n",
        ),
        false,
    );
    assert!(svg.contains(r#"text-decoration="underline""#), "{svg}");
    assert!(svg.contains(r#"text-decoration="line-through""#), "{svg}");
    assert!(svg.contains(">2<"), "{svg}");
    // A shifted run sets its own size and `y`.
    assert!(svg.matches(" font-size=\"").count() >= 2, "{svg}");
}

#[test]
fn code_spans_are_drawn_in_the_monospace_family() {
    let svg = render(
        concat!(
            "flowchart LR\n",
            "  A[run `main` now] --> B[**bold `code`** and *slanted `code`*]\n",
            "  B --> C[***both `code`***]\n",
        ),
        true,
    );
    assert!(svg.contains("--fg-code"), "{svg}");
    assert!(svg.contains(">main<"), "{svg}");
}
