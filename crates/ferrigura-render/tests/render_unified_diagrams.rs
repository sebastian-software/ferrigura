//! End-to-end rendering integration tests for the five unified-pipeline diagram types
//! (flowchart, class, ER, state, mindmap) across classic, Ferrigura light/dark/adaptive, neo,
//! hand-drawn, and animated modes.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::animation::{Animation, AnimationOrder};
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::mindmap::MindmapSection;
use ferrigura_render::style::{Roles, Tone};
use ferrigura_render::unified::Section;
use ferrigura_render::{class, er, flowchart, mindmap, state};
use ferrigura_syntax::{
    class as class_syntax, er as er_syntax, flowchart as fc_syntax, mindmap as mm_syntax,
    state as state_syntax,
};

struct RenderSetup {
    config: ferrigura_model::config::MermaidConfig,
    globals: Globals,
    light: ThemeTokens,
    dark: ThemeTokens,
}

impl RenderSetup {
    fn new(look: &str, layout_name: &str, theme: Theme, dark_theme: Theme) -> Self {
        let mut val = defaults();
        if let Some(map) = val.as_object_mut() {
            map.insert("look".to_owned(), Value::String(look.to_owned()));
            map.insert("layout".to_owned(), Value::String(layout_name.to_owned()));
        }
        let config = typed(&val).expect("valid config");
        let globals = Globals::of(&config);
        let light = ThemeTokens::from_value(&theme.variables(None));
        let dark = ThemeTokens::from_value(&dark_theme.variables(None));
        Self {
            config,
            globals,
            light,
            dark,
        }
    }

    fn theme_view(&self, adaptive: bool) -> ThemeView<'_> {
        ThemeView {
            light: &self.light,
            dark: adaptive.then_some(&self.dark),
        }
    }

    fn section(&self, tone: Tone, roles: Roles) -> Section<'_> {
        let mut s = Section::of(&self.config);
        s.tone = tone;
        s.roles = roles;
        s
    }
}

fn assert_valid_svg(svg: &str, label: &str) {
    assert!(svg.starts_with("<svg "), "{label}: missing <svg start");
    assert!(svg.ends_with("</svg>"), "{label}: missing </svg> end");
    assert!(svg.contains("viewBox="), "{label}: missing viewBox");
}

#[test]
fn flowchart_renders_shapes_markers_clusters_loops_styles_themes_and_animation() {
    let rich = "\
---
title: Full Flowchart Coverage
---
flowchart TD
  accTitle: Flowchart Accessible Title
  accDescr: Accessible description for flowchart
  subgraph sg1[\"Outer Group\"]
    direction LR
    a[Rect] --> b(Rounded)
    b -.->|dotted| c([Stadium])
    c ==> d[[Subroutine]]
    d --o e[(Cylinder)]
    e --x f((Circle))
    f <--> g(((Double Circle)))
    g o--o h{Diamond}
    h x--x i{{Hexagon}}
    i ~~~ j[/Parallelogram/]
    j --> k[\\Alt Para\\]
    k --> l[/Trapezoid\\]
    l --> m[\\Alt Trap/]
    m --> n>Asymmetric]
    n --> n
    n -->|self loop| n
    subgraph sg2[\"Inner Group\"]
      s1@{ shape: doc, label: \"Document\" } --> s2@{ shape: docs, label: \"Multi-Doc\" }
      s2 --> s3@{ shape: card, label: \"Card\" }
      s3 --> s4@{ shape: lin-rect, label: \"Lined\" }
      s4 --> s5@{ shape: notch-pent, label: \"Loop Limit\" }
      s5 --> s6@{ shape: delay, label: \"Delay\" }
      s6 --> s7@{ shape: curv-trap, label: \"Display\" }
      s7 --> s8@{ shape: tri, label: \"Extract\" }
      s8 --> s9@{ shape: flip-tri, label: \"Manual\" }
      s9 --> s10@{ shape: hourglass, label: \"Collate\" }
      s10 --> s11@{ shape: bolt, label: \"Comms\" }
      s11 --> s12@{ shape: cloud, label: \"Cloud\" }
      s12 --> s13@{ shape: bang, label: \"Bang\" }
      s13 --> s14@{ shape: brace, label: \"Brace L\" }
      s14 --> s15@{ shape: brace-r, label: \"Brace R\" }
      s15 --> s16@{ shape: braces, label: \"Braces\" }
      s16 --> s17@{ shape: text, label: \"Text Only\" }
      s17 --> s18@{ shape: fork, label: \"\" }
      s18 --> s19@{ shape: f-circ, label: \"\" }
      s19 --> s20@{ shape: sm-circ, label: \"\" }
      s20 --> s21@{ shape: fr-circ, label: \"\" }
      s21 --> s22@{ shape: cross-circ, label: \"\" }
      s22 --> s23@{ shape: sl-rect, label: \"Manual Input\" }
      s23 --> s24@{ shape: h-cyl, label: \"Direct Access\" }
      s24 --> s25@{ shape: lin-cyl, label: \"Disk\" }
      s25 --> s26@{ shape: lin-doc, label: \"Lined Doc\" }
      s26 --> s27@{ shape: tag-doc, label: \"Tagged Doc\" }
      s27 --> s28@{ shape: tag-rect, label: \"Tagged Rect\" }
      s28 --> s29@{ shape: notch-rect, label: \"Card Notch\" }
      s29 --> s30@{ shape: st-rect, label: \"Multi Proc\" }
      s30 --> s31@{ shape: win-pane, label: \"Internal\" }
      s31 --> s32@{ shape: bow-rect, label: \"Stored Data\" }
      s32 --> s33@{ shape: div-rect, label: \"Divided\" }
    end
    a --> s1
    s33 --> b
  end
  md[\"`**Bold** and *italic* text`\"] --> a
  classDef hot fill:#f9f,stroke:#333,stroke-width:2px,color:#111
  class a,h hot
  style b fill:#bbf,stroke:#f66
  linkStyle 0 stroke:#09f,stroke-width:2px
  click a \"https://example.com\" \"Go to example\" _blank
";
    let diag = fc_syntax::parse(rich).expect("parse rich flowchart");

    for (label, look, theme, tone, adaptive) in [
        ("light", "classic", Theme::ReduxColor, Tone::Light, false),
        ("dark", "classic", Theme::ReduxDarkColor, Tone::Dark, false),
        ("adaptive", "classic", Theme::ReduxColor, Tone::Light, true),
        ("neo", "neo", Theme::ReduxColor, Tone::Light, false),
        (
            "hand-drawn",
            "handDrawn",
            Theme::ReduxColor,
            Tone::Light,
            false,
        ),
    ] {
        let setup = RenderSetup::new(look, "elk", theme, Theme::ReduxDarkColor);
        let section = setup.section(tone, Roles::Flowchart);
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &section,
            globals: &setup.globals,
            theme: setup.theme_view(adaptive),
            id: "fc",
        };
        let svg = flowchart::render(&ctx).unwrap_or_else(|e| panic!("flowchart {label}: {e}"));
        assert_valid_svg(&svg, label);
    }

    // Animated flowchart (both Source and Flow orders) + elk_stages + pilot helpers.
    let small = fc_syntax::parse(
        "flowchart LR\n  A[Start] --> B{Decide}\n  B -->|yes| C[Done]\n  B -->|no| A\n",
    )
    .expect("parse small flowchart");
    let setup = RenderSetup::new("classic", "elk", Theme::ReduxColor, Theme::ReduxDarkColor);
    let section = setup.section(Tone::Light, Roles::Flowchart);
    let ctx = Context {
        fonts: None,
        diagram: &small,
        section: &section,
        globals: &setup.globals,
        theme: setup.theme_view(false),
        id: "fc_anim",
    };
    let anim_src = flowchart::render_with_animation(&ctx, Some(Animation::default()))
        .expect("animated source order");
    assert_valid_svg(&anim_src, "fc-anim-source");
    assert!(anim_src.contains("@keyframes"));

    let mut flow_anim = Animation::default();
    flow_anim.order = AnimationOrder::Flow;
    let anim_flow =
        flowchart::render_with_animation(&ctx, Some(flow_anim)).expect("animated flow order");
    assert_valid_svg(&anim_flow, "fc-anim-flow");

    let stages = flowchart::elk_stages(&ctx).expect("elk_stages");
    assert!(!stages.input.children.is_empty());

    let measured = flowchart::pilot::measured_graph(&ctx).expect("pilot measured_graph");
    assert!(measured.get("nodes").is_some());
    let geom = flowchart::pilot::elk_geometry(&ctx).expect("pilot elk_geometry");
    assert!(geom.get("nodes").is_some());
    let ns = flowchart::pilot::layout_time_ns(&ctx, false).expect("pilot layout_time_ns");
    assert!(ns > 0);
}

#[test]
fn class_diagram_renders_light_dark_adaptive_and_neo() {
    let src = "\
---
title: Domain Classes
---
classDiagram
  accTitle: Class Diagram Title
  accDescr: Class diagram description
  direction TB
  namespace Core {
    class Animal {
      <<abstract>>
      +String name
      #int age
      -bool alive$
      ~eat(food) void
      +speak()* String
    }
    class Dog {
      +String breed
      +bark() void
    }
    class Cat {
      +meow() void
    }
  }
  class Pet {
    <<interface>>
    +play() void
  }
  class Status {
    <<enumeration>>
    ACTIVE
    RETIRED
  }
  class Box~T~ {
    +T value
  }
  Animal <|-- Dog : inherits
  Animal <|-- Cat
  Pet <|.. Dog : implements
  Dog \"1\" *-- \"*\" Status : has
  Cat o-- Box : uses
  Dog --> Cat : chases
  Dog ..> Pet : depends
  Dog -- Cat
  Dog .. Cat
  Iface ()-- Dog
  Cat --() Iface2
  note for Dog \"Good boy\"
  note \"Floating class note\"
  classDef accent fill:#eef,stroke:#369,color:#123
  cssClass \"Dog\" accent
  style Cat fill:#ffe,stroke:#963
  click Dog href \"https://example.com\" \"Dog docs\" _blank
";
    let diag = class_syntax::parse(src).expect("parse class diagram");

    for (label, look, theme, tone, adaptive) in [
        (
            "class-light",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            false,
        ),
        (
            "class-dark",
            "classic",
            Theme::ReduxDarkColor,
            Tone::Dark,
            false,
        ),
        (
            "class-adaptive",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            true,
        ),
        ("class-neo", "neo", Theme::ReduxColor, Tone::Light, false),
    ] {
        let setup = RenderSetup::new(look, "elk", theme, Theme::ReduxDarkColor);
        let section = setup.section(tone, Roles::Flowchart);
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &section,
            globals: &setup.globals,
            theme: setup.theme_view(adaptive),
            id: "cls",
        };
        let svg = class::render(&ctx).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }
}

#[test]
fn er_diagram_renders_all_cardinalities_attributes_and_themes() {
    let src = "\
---
title: Shop Schema
---
erDiagram
  accTitle: Shop ER Title
  accDescr: Shop ER Description
  direction LR
  CUSTOMER[\"Customer Account\"] {
    int id PK \"surrogate key\"
    string email UK \"unique login\"
    string name
  }
  ORDER {
    int id PK
    int customer_id FK
    decimal total \"USD\"
  }
  LINE_ITEM {
    int order_id PK,FK
    int sku FK
    int qty
  }
  PRODUCT {
    int sku PK
    string title
  }
  TAG {
    string slug PK
  }
  CUSTOMER ||--o{ ORDER : places
  ORDER ||--|{ LINE_ITEM : contains
  PRODUCT |o..o| LINE_ITEM : references
  PRODUCT }|..o{ TAG : tagged
  CUSTOMER }o--|| TAG : follows
  classDef entityHot fill:#fee,stroke:#c33,color:#300
  class CUSTOMER entityHot
  style ORDER fill:#efe,stroke:#393
";
    let diag = er_syntax::parse(src).expect("parse ER diagram");

    for (label, look, theme, tone, adaptive) in [
        ("er-light", "classic", Theme::ReduxColor, Tone::Light, false),
        (
            "er-dark",
            "classic",
            Theme::ReduxDarkColor,
            Tone::Dark,
            false,
        ),
        (
            "er-adaptive",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            true,
        ),
        ("er-neo", "neo", Theme::ReduxColor, Tone::Light, false),
    ] {
        let setup = RenderSetup::new(look, "elk", theme, Theme::ReduxDarkColor);
        let section = setup.section(tone, Roles::Flowchart);
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &section,
            globals: &setup.globals,
            theme: setup.theme_view(adaptive),
            id: "er",
        };
        let svg = er::render(&ctx).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }
}

#[test]
fn state_diagram_renders_composites_concurrency_pseudo_states_notes_and_themes() {
    let src = "\
---
title: Order Lifecycle
---
stateDiagram-v2
  accTitle: State Title
  accDescr: State Description
  direction TB
  state fork_state <<fork>>
  state join_state <<join>>
  state check <<choice>>
  [*] --> Idle
  Idle --> check : submit
  check --> fork_state : valid
  check --> Failed : invalid
  state Processing {
    [*] --> Validate
    Validate --> Charge
    --
    [*] --> Reserve
    Reserve --> Pack
  }
  fork_state --> Processing
  Processing --> join_state
  join_state --> Complete
  Complete --> [*]
  Failed --> Idle : retry
  Idle : Waiting for input
  Idle : Ready
  note right of Idle : Initial state note
  note left of Processing
    Multi-line note
    on composite state
  end note
  classDef err fill:#fdd,stroke:#900,color:#600
  class Failed err
  style Complete fill:#dfd,stroke:#090
";
    let diag = state_syntax::parse(src).expect("parse state diagram");

    for (label, look, theme, tone, adaptive) in [
        (
            "state-light",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            false,
        ),
        (
            "state-dark",
            "classic",
            Theme::ReduxDarkColor,
            Tone::Dark,
            false,
        ),
        (
            "state-adaptive",
            "classic",
            Theme::ReduxColor,
            Tone::Light,
            true,
        ),
        ("state-neo", "neo", Theme::ReduxColor, Tone::Light, false),
    ] {
        let setup = RenderSetup::new(look, "elk", theme, Theme::ReduxDarkColor);
        let section = setup.section(tone, Roles::State);
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &section,
            globals: &setup.globals,
            theme: setup.theme_view(adaptive),
            id: "st",
        };
        let svg = state::render(&ctx).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }
}

#[test]
fn mindmap_renders_cose_tidy_tree_shapes_icons_and_animation() {
    let src = "\
mindmap
  root((Central Topic))
    Branch A[Square Node]
      ::icon(fa fa-book)
      Leaf 1(Rounded)
      Leaf 2)Cloud Shape(
    Branch B{{Hexagon}}
      :::urgent
      Leaf 3))Bang Shape((
      Leaf 4(\"`**Markdown** leaf`\")
    Branch C
      Deep 1
        Deep 2
          Deep 3
    Branch D
    Branch E
    Branch F
    Branch G
    Branch H
    Branch I
";
    let diag = mm_syntax::parse(src).expect("parse mindmap");

    for (label, layout_name, theme, tone, adaptive, animate) in [
        (
            "mm-cose-light",
            "cose-bilkent",
            Theme::ReduxColor,
            Tone::Light,
            false,
            false,
        ),
        (
            "mm-tidy-light",
            "tidy-tree",
            Theme::ReduxColor,
            Tone::Light,
            false,
            false,
        ),
        (
            "mm-tidy-dark",
            "tidy-tree",
            Theme::ReduxDarkColor,
            Tone::Dark,
            false,
            false,
        ),
        (
            "mm-tidy-adaptive",
            "tidy-tree",
            Theme::ReduxColor,
            Tone::Light,
            true,
            false,
        ),
        (
            "mm-tidy-animated",
            "tidy-tree",
            Theme::ReduxColor,
            Tone::Light,
            false,
            true,
        ),
    ] {
        let setup = RenderSetup::new("classic", layout_name, theme, Theme::ReduxDarkColor);
        let unified = setup.section(tone, Roles::Flowchart);
        let section = MindmapSection {
            mindmap: &setup.config.mindmap,
            unified,
            tone,
        };
        let ctx = Context {
            fonts: None,
            diagram: &diag,
            section: &section,
            globals: &setup.globals,
            theme: setup.theme_view(adaptive),
            id: "mm",
        };
        let svg = if animate {
            mindmap::render_with_animation(&ctx, Some(Animation::default()))
        } else {
            mindmap::render(&ctx)
        }
        .unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_valid_svg(&svg, label);
    }
}

#[test]
fn style_commas_and_markdown_strings_are_read_as_mermaid_13_reads_them() {
    // D706: the comma pieces of a `linkStyle default` value are joined back.
    let setup = RenderSetup::new("classic", "elk", Theme::ReduxColor, Theme::ReduxDarkColor);
    let section = setup.section(Tone::Light, Roles::Flowchart);
    let src =
        "flowchart LR\n  A --> B\n  linkStyle default stroke:#f00,font-family:Georgia,serif\n";
    let diag = fc_syntax::parse(src).expect("parse flowchart");
    let ctx = Context {
        fonts: None,
        diagram: &diag,
        section: &section,
        globals: &setup.globals,
        theme: setup.theme_view(false),
        id: "commas",
    };
    let svg = flowchart::render(&ctx).expect("renders");
    assert!(svg.contains("font-family:Georgia, serif"), "{svg}");

    // A state label that is wholly a quoted Markdown string is drawn without its quotes.
    let src = "stateDiagram-v2\n  A: \"`**md** str`\"\n";
    let diag = state_syntax::parse(src).expect("parse state diagram");
    let ctx = Context {
        fonts: None,
        diagram: &diag,
        section: &section,
        globals: &setup.globals,
        theme: setup.theme_view(false),
        id: "md",
    };
    let svg = state::render(&ctx).expect("renders");
    assert!(svg.contains(r#"font-weight="bold" x="#), "{svg}");
    assert!(!svg.contains("`"), "{svg}");
}

#[test]
fn flat_states_keep_the_authors_frame_colors_and_custom_shadow() {
    let source = "stateDiagram-v2\n classDef pinned fill:#111827,stroke:#F59E0B,color:#F9FAFB\n state Work {\n Draft --> Review : submit\n }\n class Work pinned\n";
    let diagram = state_syntax::parse(source).unwrap();
    let mut setup = RenderSetup::new("neo", "elk", Theme::ReduxColor, Theme::ReduxDarkColor);
    setup.globals.font_size = 21.0;
    setup.globals.font_size_set = true;
    let variables = Value::from(serde_json::json!({"dropShadow":"url(#drop-shadow) blur(1px)"}));
    setup.light = ThemeTokens::from_value(&Theme::ReduxColor.variables(Some(&variables)));
    let svg = state::render(&Context {
        fonts: None,
        diagram: &diagram,
        section: &setup.section(Tone::Light, Roles::State),
        globals: &setup.globals,
        theme: setup.theme_view(false),
        id: "states",
    })
    .unwrap();
    assert!(svg.contains("filter:url(#states-drop-shadow) blur(1px)"));
    assert!(svg.contains("font-size:21px"));
    assert!(svg.contains("rect.outer{fill:#111827 !important"));
    assert!(svg.contains(".cluster-label text{fill:#F9FAFB !important"));
}

#[test]
fn entity_rows_read_both_font_size_settings() {
    let diagram = er_syntax::parse("erDiagram\n direction LR\n USER ||--|| ACCOUNT : owns\n USER {\n string name\n }\n ACCOUNT {\n int id PK\n int uid FK\n }\n").unwrap();
    let mut setup = RenderSetup::new("neo", "elk", Theme::ReduxColor, Theme::ReduxDarkColor);
    setup.globals.font_size = 21.0;
    setup.globals.font_size_set = true;
    let variables = Value::from(serde_json::json!({"fontSize":"24px"}));
    setup.light = ThemeTokens::from_value(&Theme::ReduxColor.variables(Some(&variables)));
    for (theme_size, size) in [(false, 21), (true, 24)] {
        setup.globals.theme_font_size_set = theme_size;
        let svg = er::render(&Context {
            fonts: None,
            diagram: &diagram,
            section: &setup.section(Tone::Light, Roles::Flowchart),
            globals: &setup.globals,
            theme: setup.theme_view(false),
            id: "tables",
        })
        .unwrap();
        let body = svg.split_once("</style>").unwrap().1;
        assert!(body.contains(&format!("font-size:{size}px;")));
        assert!(body.contains("font-weight=\"600\""));
    }
}
