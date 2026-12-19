//! Integration tests covering mindmap design layout & painting, ER plain/wide boxes,
//! ReduxColor/ReduxDarkColor palettes, dark/adaptive stylesheets, class generalization merging
//! and terminal label placement, and state notes/styles.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::animation::{Animation, AnimationOrder};
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::design::{Roles, Tone};
use ferrigura_render::mindmap::MindmapSection;
use ferrigura_render::unified::Section;
use ferrigura_render::{class, er, flowchart, mindmap, state};
use ferrigura_syntax::{
    class::parse as parse_class, er::parse as parse_er, flowchart::parse as parse_flowchart,
    mindmap::parse as parse_mindmap, state::parse as parse_state,
};

fn setup(
    theme_name: &str,
    look: &str,
    theme: Theme,
    mutate: impl FnOnce(&mut Value),
) -> (
    ferrigura_model::config::MermaidConfig,
    Globals,
    ThemeTokens,
    ThemeTokens,
) {
    let mut val = defaults();
    if let Some(map) = val.as_object_mut() {
        map.insert("theme".to_owned(), Value::String(theme_name.to_owned()));
        map.insert("look".to_owned(), Value::String(look.to_owned()));
    }
    mutate(&mut val);
    let config = typed(&val).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&theme.variables(None));
    let dark = ThemeTokens::from_value(&Theme::ReduxDarkColor.variables(None));
    (config, globals, light, dark)
}

#[test]
fn mindmap_design_layout_paint_and_adaptive_themes() {
    let source = "\
mindmap
  root((Core Architecture))
    ::icon(fa fa-book)
    Branch Right A[Box Branch]
      Leaf A1
      Leaf A2
        Deep A2a
        Deep A2b
    Branch Right B(Rounded Branch)
      Leaf B1
      Leaf B2
    Branch Right C{{Hex Branch}}
      Leaf C1
    Branch Left D)Cloud Branch(
      Leaf D1
      Leaf D2
        Deep D2a
    Branch Left E))Bang Branch((
      Leaf E1
      Leaf E2
    Branch Left F
      Multi-line
      tall leaf
";
    let diagram = parse_mindmap(source).expect("parse rich mindmap");

    let mut flow_anim = Animation::default();
    flow_anim.order = AnimationOrder::Flow;
    let mut source_anim = Animation::default();
    source_anim.order = AnimationOrder::Source;

    // Default layout (not tidy-tree) with design = Some(...) exercises mindmap::design::lay_out
    // and mindmap::paint!
    for (tone, adaptive, anim) in [
        (Some(Tone::Light), false, None),
        (Some(Tone::Dark), false, None),
        (Some(Tone::Light), true, Some(flow_anim)),
        (Some(Tone::Light), false, Some(source_anim)),
    ] {
        let (config, globals, light, dark) =
            setup("default", "classic", Theme::ReduxColor, |val| {
                if let Some(map) = val.as_object_mut() {
                    map.insert(
                        "layout".to_owned(),
                        Value::String("cose-bilkent".to_owned()),
                    );
                }
            });
        let mut unified = Section::of(&config);
        unified.design = tone;
        unified.roles = Roles::Flowchart;
        let section = MindmapSection {
            mindmap: &config.mindmap,
            unified,
            look: tone,
        };
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "mm-design",
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            globals: &globals,
            section: &section,
        };
        let svg = mindmap::render_with_animation(&ctx, anim).expect("render design mindmap");
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("Core") && svg.contains("Architecture"));
    }

    // Plain root shape (non-circle) in design mode exercises the non-mindmapRoot branch.
    let plain_root = parse_mindmap("mindmap\n  Root\n    Child 1\n      Sub 1\n    Child 2\n")
        .expect("parse plain root");
    let (config, globals, light, _) = setup("default", "classic", Theme::ReduxColor, |val| {
        if let Some(map) = val.as_object_mut() {
            map.insert(
                "layout".to_owned(),
                Value::String("cose-bilkent".to_owned()),
            );
        }
    });
    let mut unified = Section::of(&config);
    unified.design = Some(Tone::Light);
    let section = MindmapSection {
        mindmap: &config.mindmap,
        unified,
        look: Some(Tone::Light),
    };
    let ctx = Context {
        fonts: None,
        diagram: &plain_root,
        id: "mm-plain",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    let svg = mindmap::render(&ctx).expect("render plain root design mindmap");
    assert!(svg.contains("Root"));
}

#[test]
fn er_plain_boxes_wide_headers_html_labels_false_and_palettes() {
    let source = "\
erDiagram
    A ||--o{ B : links
    VERY_LONG_ENTITY_NAME_WIDER_THAN_ATTRIBUTES ||--|{ SHORT : owns
    VERY_LONG_ENTITY_NAME_WIDER_THAN_ATTRIBUTES {
        int id PK \"primary\"
        text x
    }
    SHORT {
        int k
    }
    PLAIN_WIDE_ENTITY_WITHOUT_ANY_ATTRIBUTES }o..o{ A : notes
";
    let diagram = parse_er(source).expect("parse er");

    // Classic neo look with ReduxColor + htmlLabels = false (1.25 scale in attribute_table)
    let (config, globals, light, _) = setup("redux-color", "neo", Theme::ReduxColor, |val| {
        if let Some(map) = val.as_object_mut() {
            map.insert("htmlLabels".to_owned(), Value::Bool(false));
        }
    });
    let section = Section::of(&config);
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        id: "er-neo",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    let svg_neo = er::render(&ctx).expect("render er neo");
    assert!(svg_neo.contains("VERY_LONG_ENTITY_NAME"));

    // Dark + adaptive + non-bare look name (exercises safe_look fallback and adaptive CSS)
    for (adaptive, design) in [(false, None), (true, None), (true, Some(Tone::Light))] {
        let (config, globals, light, dark) = setup(
            "redux-dark-color",
            "bad look!",
            Theme::ReduxDarkColor,
            |_| {},
        );
        let mut section = Section::of(&config);
        section.design = design;
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "er-adapt",
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            globals: &globals,
            section: &section,
        };
        let svg = er::render(&ctx).expect("render er dark/adaptive");
        assert!(svg.starts_with("<svg"));
    }
}

#[test]
fn class_palettes_generalization_tree_and_terminal_labels() {
    let source = "\
classDiagram
    class Base {
        +id: int
        +run() void
    }
    class ChildA {
        +a()
    }
    class ChildB {
        +b()
    }
    class ChildC {
        +c()
    }
    class Peer {
        +p()
    }
    Base <|-- ChildA
    Base <|-- ChildB
    Base <|-- ChildC
    ChildA \"1\" --> \"0..*\" Peer : uses
    ChildB \"0..1\" *-- \"1..*\" Peer : owns
    ChildC \"many\" o-- \"one\" Base : refs
";
    let diagram = parse_class(source).expect("parse class");

    for (theme_name, look, theme, adaptive, design) in [
        ("redux-color", "neo", Theme::ReduxColor, false, None),
        (
            "redux-dark-color",
            "neo",
            Theme::ReduxDarkColor,
            false,
            None,
        ),
        ("redux-color", "neo", Theme::ReduxColor, true, None),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            false,
            Some(Tone::Light),
        ),
        (
            "dark",
            "classic",
            Theme::ReduxDarkColor,
            false,
            Some(Tone::Dark),
        ),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            true,
            Some(Tone::Light),
        ),
    ] {
        let (config, globals, light, dark) = setup(theme_name, look, theme, |_| {});
        let mut section = Section::of(&config);
        section.design = design;
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "cls-test",
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            globals: &globals,
            section: &section,
        };
        let svg = class::render(&ctx).expect("render class");
        assert!(svg.contains("Base"));
    }
    // Class diagram with custom accentColor (valid 6-digit, valid 3-digit, low-contrast, invalid)
    // exercises design::custom_accent and design::write_class_declarations.
    for (accent, tone) in [
        ("#1D4ED8", Tone::Light),
        ("#059", Tone::Light),
        ("#60A5FA", Tone::Dark),
        ("#EEEEEE", Tone::Light),
        ("not-hex", Tone::Light),
    ] {
        let (config, globals, light, _) = setup("default", "classic", Theme::ReduxColor, |val| {
            if let Some(map) = val.as_object_mut() {
                let vars = Value::from(serde_json::json!({ "accentColor": accent }));
                map.insert("themeVariables".to_owned(), vars);
            }
        });
        let mut section = Section::of(&config);
        section.design = Some(tone);
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "cls-accent",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        assert!(class::render(&ctx).is_ok());
    }
}

#[test]
fn state_and_flowchart_palettes_overrides_and_adaptive_styles() {
    let state_src = "\
stateDiagram-v2
    [*] --> Idle
    state Active {
        [*] --> Running
        Running --> Paused : pause
        Paused --> Running : resume
        note right of Running
            Working hard
        end note
        note left of Paused : Held
    }
    Idle --> Active : start
    Active --> [*] : stop
    note left of Active : Composite note
";
    let state_diag = parse_state(state_src).expect("parse state");

    for (theme_name, look, theme, adaptive, design) in [
        ("redux-color", "neo", Theme::ReduxColor, false, None),
        (
            "redux-dark-color",
            "neo",
            Theme::ReduxDarkColor,
            false,
            None,
        ),
        ("redux-color", "neo", Theme::ReduxColor, true, None),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            false,
            Some(Tone::Light),
        ),
        (
            "dark",
            "classic",
            Theme::ReduxDarkColor,
            false,
            Some(Tone::Dark),
        ),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            true,
            Some(Tone::Light),
        ),
    ] {
        let (config, globals, light, dark) = setup(theme_name, look, theme, |_| {});
        let mut section = Section::of(&config);
        section.design = design;
        let ctx = Context {
            fonts: None,
            diagram: &state_diag,
            id: "st-style",
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            globals: &globals,
            section: &section,
        };
        let svg = state::render(&ctx).expect("render state");
        assert!(svg.contains("Working") && svg.contains("hard"));
    }

    let fc_diag = parse_flowchart(
        "flowchart LR\n\
         S([Start]) --> P[Process]\n\
         P --> D{Decide}\n\
         D --> D\n\
         D --> Q[Follow]\n\
         Q --> E([End])\n\
         P ~~~ S\n",
    )
    .expect("parse fc");
    for (theme_name, look, theme, adaptive, design, override_vars, accent) in [
        (
            "redux-color",
            "neo",
            Theme::ReduxColor,
            false,
            None,
            false,
            None,
        ),
        (
            "redux-dark-color",
            "neo",
            Theme::ReduxDarkColor,
            false,
            None,
            false,
            None,
        ),
        (
            "redux-color",
            "neo",
            Theme::ReduxColor,
            true,
            None,
            false,
            None,
        ),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            false,
            Some(Tone::Light),
            false,
            None,
        ),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            false,
            Some(Tone::Light),
            true,
            Some("#1D4ED8"),
        ),
        (
            "dark",
            "classic",
            Theme::ReduxDarkColor,
            false,
            Some(Tone::Dark),
            true,
            Some("#60A5FA"),
        ),
        (
            "default",
            "classic",
            Theme::ReduxColor,
            true,
            Some(Tone::Light),
            true,
            Some("#059"),
        ),
    ] {
        let (config, globals, light, dark) = setup(theme_name, look, theme, |val| {
            if override_vars && let Some(map) = val.as_object_mut() {
                let mut obj = serde_json::json!({
                    "mainBkg": "#eef4ff",
                    "nodeBorder": "#336699",
                    "primaryColor": "#225588",
                    "lineColor": "#444444"
                });
                if let Some(acc) = accent {
                    obj["accentColor"] = serde_json::json!(acc);
                }
                map.insert("themeVariables".to_owned(), Value::from(obj));
            }
        });
        let mut section = Section::of(&config);
        section.design = design;
        if design.is_some() {
            section.roles = Roles::Flowchart;
        }
        let ctx = Context {
            fonts: None,
            diagram: &fc_diag,
            id: "fc-style",
            theme: ThemeView {
                light: &light,
                dark: adaptive.then_some(&dark),
            },
            globals: &globals,
            section: &section,
        };
        let svg = flowchart::render(&ctx).expect("render fc style");
        assert!(svg.starts_with("<svg"));
    }
}
