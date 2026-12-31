//! The nodes that hold the embedded diagrams of a flowchart or a state diagram
//! (`docs/decisions/0029-embedded-diagrams.md`): the frame, the panel, the drawing and the box of a
//! folded block. How a block's text becomes a drawing is the facade's part and tested there.

use std::sync::Arc;

use ferrigura_model::config::{MermaidConfig, defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_render::animation::Animation;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::unified::Section;
use ferrigura_render::unified::embed::{Block, Content, Drawing};
use ferrigura_render::{flowchart, state};

/// A drawing 200 wide and 90 high, as a renderer writes it.
const DRAWING: &str = "<svg id=\"d__x\" width=\"100%\" style=\"max-width: 200px;\" viewBox=\"-8 -8 200 90\" class=\"pie\"><path d=\"M0,0\"/></svg>";

fn drawn(id: &str) -> Block {
    Block {
        id: id.to_owned(),
        content: Content::Drawn(Arc::new(Drawing::new(DRAWING).expect("a drawing"))),
    }
}

fn folded(id: &str, kind: &str) -> Block {
    Block {
        id: id.to_owned(),
        content: Content::Folded(kind.to_owned()),
    }
}

/// Renders a host with `blocks` in the default look, for both color schemes if `dark` is set. Only a
/// flowchart takes the `animation`.
fn render_with(text: &str, blocks: &[Block], dark: bool, animation: Option<Animation>) -> String {
    let mut value = defaults();
    let map = value.as_object_mut().expect("an object");
    map.insert("look".to_owned(), "neo".to_owned().into());
    let config: MermaidConfig = typed(&value).expect("a valid configuration");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let night = ThemeTokens::from_value(&Theme::ReduxDarkColor.variables(None));
    let mut section = Section::of(&config);
    section.blocks = blocks;
    macro_rules! draw {
        ($module:ident, $render:ident $(, $animation:expr)?) => {{
            let diagram = ferrigura_syntax::$module::parse(text).expect("parses");
            let context = Context {
                fonts: None,
                diagram: &diagram,
                section: &section,
                globals: &globals,
                theme: ThemeView {
                    light: &light,
                    dark: dark.then_some(&night),
                },
                id: "d",
            };
            $module::$render(&context $(, $animation)?).expect("renders")
        }};
    }
    if text.starts_with("flowchart") {
        draw!(flowchart, render_with_animation, animation)
    } else {
        draw!(state, render)
    }
}

fn render(text: &str, blocks: &[Block]) -> String {
    render_with(text, blocks, false, None)
}

/// The start tag of the first element of `svg` that starts with `start`.
fn tag<'a>(svg: &'a str, start: &str) -> &'a str {
    let at = svg.find(start).unwrap_or_else(|| panic!("{start}\n{svg}"));
    let rest = &svg[at..];
    &rest[..=rest.find('>').expect("the tag closes")]
}

/// The numbers of the attributes `names` of a tag.
fn numbers<const N: usize>(tag: &str, names: [&str; N]) -> [f64; N] {
    names.map(|name| {
        let (_, value) = tag
            .split_once(&format!(" {name}=\""))
            .unwrap_or_else(|| panic!("{name}: {tag}"));
        let (value, _) = value.split_once('"').expect("the value closes");
        value.parse().unwrap_or_else(|_| panic!("{name}: {value}"))
    })
}

const BOX: [&str; 4] = ["x", "y", "width", "height"];

/// The frame of the node `id`, in the coordinates of the drawing.
fn frame(svg: &str, id: &str) -> ([f64; 4], String) {
    let at = ["flowchart", "state"]
        .iter()
        .find_map(|kind| svg.find(&format!(" id=\"d-{kind}-{id}-")))
        .expect("the node");
    let node = tag(&svg[svg[..at].rfind("<g").expect("a group")..], "<g").to_owned();
    let (_, place) = node.split_once("translate(").expect("a place");
    let (place, _) = place.split_once(')').expect("a place");
    let (x, y) = place.split_once(", ").expect("two numbers");
    let (x, y): (f64, f64) = (x.parse().expect("a number"), y.parse().expect("a number"));
    let rect = tag(&svg[at..], "<rect class=\"basic label-container\"").to_owned();
    let [left, top, width, height] = numbers(&rect, BOX);
    ([x + left, y + top, width, height], rect)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

const FLOWCHART: &str = "flowchart LR\n  A --> x\n  mermaid x[\"A title\"] {\n    pie\n  }\n";
const STATE: &str = "stateDiagram-v2\n  [*] --> x\n  mermaid x[\"A title\"] {\n    pie\n  }\n";

#[test]
fn a_drawing_stands_at_its_size_on_a_panel_in_the_frame() {
    for text in [FLOWCHART, STATE] {
        for titled in [true, false] {
            let text = if titled {
                text.to_owned()
            } else {
                text.replace("[\"A title\"]", "")
            };
            let svg = render(&text, &[drawn("x")]);
            let (frame, rect) = frame(&svg, "x");
            assert!(close(numbers(&rect, ["rx"])[0], 8.0), "{rect}");
            let panel = tag(&svg, "<rect class=\"diagram-panel\"");
            let [x, y, width, height] = numbers(panel, BOX);
            // 8 to the frame on every side, and the title's band above.
            assert!(close(x - frame[0], 8.0), "{x} {frame:?}");
            assert!(close(x + width, frame[0] + frame[2] - 8.0), "{x} {frame:?}");
            assert!(
                close(y + height, frame[1] + frame[3] - 8.0),
                "{y} {frame:?}"
            );
            if titled {
                assert!(y - frame[1] > 20.0, "{y} {frame:?}");
            } else {
                assert!(close(y - frame[1], 8.0), "{y} {frame:?}");
            }
            let inner = tag(&svg, "<svg id=\"d__x\"");
            assert!(
                !inner.contains("100%") && !inner.contains("style="),
                "{inner}"
            );
            let drawing = numbers(inner, BOX);
            assert_eq!([drawing[2], drawing[3]], [200.0, 90.0]);
            assert!(
                close(drawing[0] + 100.0, x + width / 2.0),
                "{inner} {panel}"
            );
            assert!(
                close(drawing[1] + 45.0, y + height / 2.0),
                "{inner} {panel}"
            );
            assert_eq!(inner.contains(" aria-label=\"A title\""), titled, "{inner}");
        }
    }
}

#[test]
fn a_title_wider_than_the_drawing_widens_the_frame_and_does_not_wrap() {
    let title = "A title that is much longer than the drawing below it is wide, on one line";
    let svg = render(&FLOWCHART.replace("A title", title), &[drawn("x")]);
    let (frame, _) = frame(&svg, "x");
    assert!(frame[2] > 400.0, "{frame:?}");
    let [_, y] = numbers(tag(&svg, "<rect class=\"diagram-panel\""), ["x", "y"]);
    assert!(y - frame[1] < 32.0, "{y} {frame:?}");
}

#[test]
fn a_block_without_a_drawing_keeps_an_empty_panel() {
    let svg = render(FLOWCHART, &[]);
    let panel = tag(&svg, "<rect class=\"diagram-panel\"");
    assert_eq!(numbers(panel, ["width", "height"]), [120.0, 60.0]);
    assert_eq!(svg.matches("<svg").count(), 1);
}

#[test]
fn the_author_styles_the_frame_of_a_block() {
    let text = format!("{FLOWCHART}  style x stroke:#d00,stroke-dasharray:4\n");
    let (_, rect) = frame(&render(&text, &[drawn("x")]), "x");
    assert!(rect.contains("stroke:#d00"), "{rect}");
    assert!(rect.contains("stroke-dasharray:4"), "{rect}");
}

#[test]
fn a_folded_block_is_a_box_with_the_title_and_the_type() {
    for text in [FLOWCHART, STATE] {
        let text =
            format!("{text}  x@{{ view: collapsed }}\n  classDef hot stroke:#d00\n  class x hot\n");
        let svg = render(&text, &[folded("x", "sequence")]);
        assert!(!svg.contains("class=\"diagram-panel\""), "{svg}");
        assert!(svg.contains(">SEQUENCE</tspan>"), "{svg}");
        let (_, marks) = svg
            .split_once("<g class=\"fold-marks\">")
            .expect("the marks");
        assert!(marks.starts_with("<polyline points="), "{marks}");
        assert!(marks.contains("stroke:#d00;stroke-width:1.6"), "{marks}");
        let (wide, _) = frame(&svg, "x");
        // Without a type, the picture stands alone in the middle of a narrower box.
        let (narrow, _) = frame(&render(&text, &[folded("x", "")]), "x");
        assert!(narrow[2] < wide[2], "{narrow:?} {wide:?}");
        assert!(close(narrow[3], wide[3]), "{narrow:?} {wide:?}");
    }
}

#[test]
fn a_folded_block_without_a_title_shows_its_id() {
    let text = "flowchart LR\n  mermaid login {\n    pie\n  }\n  login@{ view: collapsed }\n";
    let svg = render(text, &[folded("login", "pie")]);
    assert!(svg.contains(">login</tspan>"), "{svg}");
}

#[test]
fn a_block_in_a_collapsed_subgraph_is_hidden_with_it() {
    let text = "flowchart LR\n  A --> x\n  subgraph s\n    mermaid x {\n      pie\n    }\n  end\n";
    let open = render(text, &[drawn("x")]);
    assert!(open.contains("class=\"diagram-block\""), "{open}");
    let svg = render(&format!("{text}  s@{{ view: collapsed }}\n"), &[drawn("x")]);
    assert!(!svg.contains("class=\"diagram-block\""), "{svg}");
    assert!(!svg.contains("class=\"host\""), "{svg}");
}

#[test]
fn a_link_goes_around_the_drawing_unless_that_has_links() {
    for text in [FLOWCHART, STATE] {
        let text = format!("{text}  click x \"https://example.com/\" \"tip\"\n");
        let around = |block: Block| {
            let svg = render(&text, &[block]);
            let (before, after) = svg
                .split_once("<g class=\"diagram-block\">")
                .expect("a block");
            let inside = before.matches("<a ").count() > before.matches("</a>").count();
            assert_eq!(inside, after.contains("</g></a>"), "{svg}");
            inside
        };
        assert!(around(drawn("x")), "{text}");
        let linked = DRAWING.replace("<path d=\"M0,0\"/>", "<a href=\"#\"><path d=\"M0,0\"/></a>");
        let linked = Drawing::new(&linked).expect("a drawing");
        assert!(!around(Block {
            id: "x".to_owned(),
            content: Content::Drawn(Arc::new(linked)),
        }));
    }
}

/// The start tag of the link around the drawing of a block.
fn link_around_the_drawing(svg: &str) -> &str {
    let (before, _) = svg
        .split_once("<g class=\"diagram-block\">")
        .expect("a block");
    let link = &before[before.rfind('<').expect("a tag")..];
    assert!(link.starts_with("<a "), "{link}");
    link
}

#[test]
fn the_link_around_the_drawing_opens_what_the_link_of_the_node_opens() {
    let text = format!("{FLOWCHART}  click x \"https://example.com/\" _blank\n");
    let svg = render(&text, &[drawn("x")]);
    assert_eq!(
        link_around_the_drawing(&svg),
        "<a xlink:href=\"https://example.com/\" target=\"_blank\">"
    );
    // The link to a node follows the id that the node has in the document. The text holds the
    // placeholder that `#37;`, a percent sign, is until the drawing is done.
    let text =
        format!("{STATE}  state \"A\" as Aﬂ°°37¶ß41\n  click x href \"#d-state-Aﬂ°°37¶ß41-1\"\n");
    let svg = render(&text, &[drawn("x")]);
    let link = link_around_the_drawing(&svg);
    assert_eq!(link, "<a xlink:href=\"#d-state-A%2541-1\">");
    assert_eq!(svg.matches(link.trim_end_matches('>')).count(), 2, "{svg}");
}

#[test]
fn a_drawing_appears_with_its_node() {
    let animation = Animation::new(1.0).expect("a speed");
    let svg = render_with(FLOWCHART, &[drawn("x")], false, Some(animation));
    // The rule of the group around an element, which says when the group appears.
    let rule = |element: &str| {
        let at = svg.find(element).expect("the element");
        let (_, class) = svg[..at]
            .rsplit_once("<g class=\"d-draw-")
            .expect("a group of the animation");
        let (class, _) = class.split_once('"').expect("the class ends");
        let (_, rule) = svg
            .split_once(&format!(".d-draw-{class}{{"))
            .expect("a rule");
        rule.split_once('}').expect("the rule ends").0
    };
    let block = rule("<g class=\"diagram-block\">");
    assert_eq!(block, rule(" id=\"d-flowchart-x-"));
    assert_ne!(block, rule(" id=\"d-flowchart-A-"));
}

#[test]
fn the_rules_of_a_host_with_blocks_name_its_own_group() {
    for text in [FLOWCHART, STATE] {
        for dark in [false, true] {
            let svg = render_with(text, &[drawn("x")], dark, None);
            let (_, style) = svg.split_once("<style>").expect("a style sheet");
            let (style, body) = style.split_once("</style>").expect("a style sheet");
            for (at, _) in style.match_indices("#d ") {
                assert!(style[at..].starts_with("#d .diagram-panel{"), "{style}");
            }
            assert!(style.contains("#d{--diagramPanel:"), "{style}");
            assert_eq!(style.contains("light-dark("), dark, "{style}");
            // The blocks follow the host's content, outside of its group.
            let host = body.find("<g class=\"host\">").expect("the host's group");
            let block = body.find("<g class=\"diagram-block\">").expect("a block");
            let between = &body[host..block];
            assert_eq!(
                between.matches("<g").count(),
                between.matches("</g>").count(),
                "{between}"
            );
        }
    }
}

#[test]
fn a_text_without_a_root_or_a_view_box_is_no_drawing() {
    for text in [
        "",
        "<g/>",
        "<svg",
        "<svg id=\"a\"></svg>",
        "<svg viewBox=\"0 0\"></svg>",
        "<svg viewBox=\"0 0 10\"></svg>",
        "<svg viewBox=\"0 0 ten 10\"></svg>",
        "<svg viewBox=\"0 0 10 ten\"></svg>",
        "<svg viewBox=\"0 0 10 10></svg>",
    ] {
        assert!(Drawing::new(text).is_none(), "{text}");
    }
}
